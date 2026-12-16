//! Building and inspecting graft repositories against real git repos.

// Fixture helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use graft_core::{CommitId, GraftId, GraftName};
use graft_root::graft::{
    ChangeKind, Cloned, FileCloner, GraftRepo, branch_name, create_worktree, unified_diff,
};
use graft_root::{Repo, RootError};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Graft Test")
        .env("GIT_AUTHOR_EMAIL", "test@graft.invalid")
        .env("GIT_COMMITTER_NAME", "Graft Test")
        .env("GIT_COMMITTER_EMAIL", "test@graft.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

/// Copies files and counts calls, standing in for the reflink cloner.
#[derive(Default)]
struct CountingCopier(AtomicUsize, std::sync::Mutex<Vec<(u64, u64)>>);

impl FileCloner for CountingCopier {
    fn will_clone(&self, files: u64, bytes: u64) {
        assert_eq!(self.0.load(Ordering::Relaxed), 0, "told before cloning");
        self.1.lock().unwrap().push((files, bytes));
    }

    fn clone_file(&self, src: &Path, dst: &Path) -> std::io::Result<Cloned> {
        if dst.exists() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::copy(src, dst)?;
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Cloned {
            dest: std::fs::File::open(dst)?,
            source: std::fs::File::open(src)?,
        })
    }
}

/// A Root with nested files, an executable, a symlink and an ignored file.
fn root_repo() -> (tempfile::TempDir, CommitId) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(p.join("src/deep")).unwrap();
    std::fs::write(p.join("README.md"), "hello\n").unwrap();
    std::fs::write(p.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(p.join("src/deep/mod.rs"), "// deep\n").unwrap();
    std::fs::write(p.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    std::fs::write(p.join(".gitignore"), "target/\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("README.md", p.join("link")).unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "base"]);
    let head = git(p, &["rev-parse", "HEAD"]).parse().unwrap();
    (dir, head)
}

fn name(s: &str) -> GraftName {
    s.parse().unwrap()
}

fn make_graft(
    root_dir: &Path,
    base: &CommitId,
    graft_name: &str,
) -> (tempfile::TempDir, std::path::PathBuf, CountingCopier) {
    let root = Repo::discover(root_dir).unwrap();
    let home = tempfile::tempdir().unwrap();
    let dest = home.path().join(graft_name);
    let copier = CountingCopier::default();
    create_worktree(&root, &dest, &branch_name(&name(graft_name)), base, &copier).unwrap();
    (home, dest, copier)
}

#[test]
fn creates_a_clean_checkout_sharing_roots_objects() {
    let (root_dir, base) = root_repo();
    let (_home, dest, copier) = make_graft(root_dir.path(), &base, "auth");

    assert_eq!(
        std::fs::read_to_string(dest.join("src/deep/mod.rs")).unwrap(),
        "// deep\n"
    );
    assert_eq!(
        git(&dest, &["status", "--porcelain"]),
        "",
        "graft must start clean"
    );
    assert_eq!(git(&dest, &["rev-parse", "HEAD"]), base.as_str());
    assert_eq!(
        git(&dest, &["symbolic-ref", "HEAD"]),
        "refs/heads/graft/auth"
    );
    // Shares Root's object store instead of copying it.
    let alternates = std::fs::read_to_string(dest.join(".git/objects/info/alternates")).unwrap();
    assert!(alternates.trim_end().ends_with("objects"), "{alternates}");
    assert_eq!(git(&dest, &["count-objects"]), "0 objects, 0 kilobytes");
    git(&dest, &["fsck", "--no-progress"]);
    // Every clean regular file was cloned from Root's working tree.
    assert_eq!(copier.0.load(Ordering::Relaxed), 5);
    // ...and announced first, with the size of those five files.
    let size: u64 = [
        ".gitignore",
        "README.md",
        "src/lib.rs",
        "src/deep/mod.rs",
        "run.sh",
    ]
    .iter()
    .map(|f| std::fs::metadata(root_dir.path().join(f)).unwrap().len())
    .sum();
    let announced = copier.1.lock().unwrap().clone();
    assert_eq!(announced, vec![(5, size)]);
    // `root` remote points at Root.
    let url = git(&dest, &["remote", "get-url", "root"]);
    assert_eq!(Path::new(&url), root_dir.path().canonicalize().unwrap());
}

#[cfg(unix)]
#[test]
fn preserves_modes_and_symlinks() {
    use std::os::unix::fs::PermissionsExt;
    let (root_dir, base) = root_repo();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "modes");
    let mode = std::fs::metadata(dest.join("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "run.sh must stay executable");
    assert_eq!(
        std::fs::read_link(dest.join("link")).unwrap(),
        Path::new("README.md")
    );
}

#[test]
fn dirty_root_files_come_from_the_object_store() {
    let (root_dir, base) = root_repo();
    std::fs::write(root_dir.path().join("README.md"), "uncommitted edit\n").unwrap();
    std::fs::write(root_dir.path().join("untracked.txt"), "not in git\n").unwrap();
    std::fs::create_dir(root_dir.path().join("target")).unwrap();
    std::fs::write(root_dir.path().join("target/big"), "ignored\n").unwrap();

    let (_home, dest, copier) = make_graft(root_dir.path(), &base, "dirty");
    assert_eq!(
        std::fs::read_to_string(dest.join("README.md")).unwrap(),
        "hello\n"
    );
    assert!(!dest.join("untracked.txt").exists());
    assert!(!dest.join("target").exists());
    assert_eq!(
        copier.0.load(Ordering::Relaxed),
        4,
        "README.md must not be cloned"
    );
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
}

#[test]
fn an_older_base_is_checked_out_exactly() {
    let (root_dir, base) = root_repo();
    let p = root_dir.path();
    std::fs::write(p.join("src/lib.rs"), "pub fn b() {}\n").unwrap();
    std::fs::write(p.join("NEW.md"), "new\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "second"]);

    let (_home, dest, _) = make_graft(p, &base, "old");
    assert_eq!(
        std::fs::read_to_string(dest.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n"
    );
    assert!(!dest.join("NEW.md").exists());
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
}

#[test]
fn applies_git_filters_when_writing_from_objects() {
    let (root_dir, _) = root_repo();
    let p = root_dir.path();
    std::fs::write(p.join(".gitattributes"), "*.txt text eol=crlf\n").unwrap();
    std::fs::write(p.join("notes.txt"), "one\ntwo\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "crlf"]);
    let head: CommitId = git(p, &["rev-parse", "HEAD"]).parse().unwrap();
    // Force the object path by dirtying Root's copy.
    std::fs::write(p.join("notes.txt"), "dirty\r\n").unwrap();

    let (_home, dest, _) = make_graft(p, &head, "filters");
    assert_eq!(
        std::fs::read(dest.join("notes.txt")).unwrap(),
        b"one\r\ntwo\r\n"
    );
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
}

#[test]
fn files_under_changed_attributes_come_from_the_object_store() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    git(p, &["config", "filter.caps.clean", "tr A-Z a-z"]);
    git(p, &["config", "filter.caps.smudge", "tr a-z A-Z"]);
    std::fs::create_dir(p.join("sub")).unwrap();
    std::fs::write(p.join(".gitattributes"), "*.md text\n").unwrap();
    std::fs::write(p.join("top.txt"), "top\n").unwrap();
    std::fs::write(p.join("sub/.gitattributes"), "*.txt filter=caps\n").unwrap();
    std::fs::write(p.join("sub/file.txt"), "ONE\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "filtered"]);
    git(p, &["rm", "-q", "--cached", "sub/.gitattributes"]);
    git(p, &["commit", "-q", "-m", "drop filter"]);
    let base: CommitId = git(p, &["rev-parse", "HEAD"]).parse().unwrap();
    // Root goes back to the filtered commit, so its copy of sub/file.txt
    // is smudged and does not hold what the base checks out.
    git(p, &["reset", "-q", "--hard", "HEAD^"]);
    assert_eq!(
        std::fs::read_to_string(p.join("sub/file.txt")).unwrap(),
        "ONE\n"
    );

    let (_home, dest, copier) = make_graft(p, &base, "attrs");
    assert_eq!(
        std::fs::read_to_string(dest.join("sub/file.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(
        copier.0.load(Ordering::Relaxed),
        2,
        "only files outside sub/ are cloned"
    );
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
}

#[test]
fn refuses_trees_with_paths_that_escape() {
    let (root_dir, _) = root_repo();
    let p = root_dir.path();
    let blob = git(p, &["hash-object", "-w", "README.md"]);
    let mut checked = 0;
    for bad in [".git", ".GIT", "..", "."] {
        let inner = with_stdin(p, &["mktree"], &format!("100644 blob {blob}\tconfig\n")).unwrap();
        // Older or stricter gits refuse to build some of these trees at all.
        let Some(tree) = with_stdin(p, &["mktree"], &format!("040000 tree {inner}\t{bad}\n"))
        else {
            continue;
        };
        let commit: CommitId = git(p, &["commit-tree", &tree, "-m", "evil"])
            .parse()
            .unwrap();
        let root = Repo::discover(p).unwrap();
        let home = tempfile::tempdir().unwrap();
        let dest = home.path().join("evil");
        let err = create_worktree(
            &root,
            &dest,
            "graft/evil",
            &commit,
            &CountingCopier::default(),
        )
        .unwrap_err();
        // gix rejects some names while building the index; Graft's own
        // validation catches the rest. Either way the graft is refused.
        let refused = matches!(err, RootError::UnsafePath { .. })
            || format!("{err:?}").contains("is invalid");
        assert!(refused, "{bad}: {err:?}");
        assert!(!home.path().join("config").exists());
        checked += 1;
    }
    assert!(
        checked > 0,
        "git refused every malicious tree; the test checked nothing"
    );
}

/// Runs git with `input` on stdin; `None` if git fails.
fn with_stdin(dir: &Path, args: &[&str], input: &str) -> Option<String> {
    use std::io::Write;
    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).unwrap().trim().to_owned())
}

#[test]
fn reports_changes_since_the_base() {
    let (root_dir, base) = root_repo();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "work");
    let graft = GraftRepo::open(&dest).unwrap();
    assert_eq!(graft.changes_since(&base).unwrap(), Vec::new());

    std::fs::write(dest.join("src/lib.rs"), "pub fn changed() {}\n").unwrap();
    std::fs::remove_file(dest.join("src/deep/mod.rs")).unwrap();
    std::fs::write(dest.join("added.txt"), "new\n").unwrap();
    std::fs::create_dir(dest.join("target")).unwrap();
    std::fs::write(dest.join("target/out"), "ignored\n").unwrap();
    // A committed change counts too.
    std::fs::write(dest.join("README.md"), "committed\n").unwrap();
    git(&dest, &["commit", "-q", "-am", "edit readme"]);

    let changes: Vec<_> = graft
        .changes_since(&base)
        .unwrap()
        .into_iter()
        .map(|c| (c.path.display().to_string(), c.kind))
        .collect();
    assert_eq!(
        changes,
        [
            ("README.md".to_owned(), ChangeKind::Modified),
            ("added.txt".to_owned(), ChangeKind::Added),
            ("src/deep/mod.rs".to_owned(), ChangeKind::Deleted),
            ("src/lib.rs".to_owned(), ChangeKind::Modified),
        ]
    );
}

#[test]
fn detects_uncommitted_and_unintegrated_work() {
    let (root_dir, base) = root_repo();
    let root = Repo::discover(root_dir.path()).unwrap();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "safety");
    let graft = GraftRepo::open(&dest).unwrap();
    assert_eq!(
        graft.uncommitted_paths().unwrap(),
        Vec::<std::path::PathBuf>::new()
    );
    assert_eq!(graft.unintegrated(&root).unwrap(), Vec::new());

    std::fs::write(dest.join("README.md"), "edit\n").unwrap();
    assert_eq!(graft.uncommitted_paths().unwrap(), [Path::new("README.md")]);

    git(&dest, &["commit", "-q", "-am", "edit"]);
    assert_eq!(
        graft.uncommitted_paths().unwrap(),
        Vec::<std::path::PathBuf>::new()
    );
    let lost = graft.unintegrated(&root).unwrap();
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert_eq!(lost[0].commit.as_str(), git(&dest, &["rev-parse", "HEAD"]));

    // Once Root has the commit, nothing would be lost.
    git(
        root_dir.path(),
        &["fetch", "-q", dest.to_str().unwrap(), "graft/safety"],
    );
    let root = Repo::discover(root_dir.path()).unwrap();
    assert_eq!(graft.unintegrated(&root).unwrap(), Vec::new());
}

#[test]
fn the_change_time_stamp_moves_when_a_file_is_rewritten_in_place() {
    // The sweep in `changed_paths_after` rests on this: no process can set
    // an inode's change time back, so rewriting a file always leaves a mark
    // there even when size and mtime are restored. Asserted on its own so a
    // platform that timestamps coarsely says so here rather than as a landing
    // that silently drops a gate's edit.
    use std::os::unix::fs::MetadataExt as _;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("generated");
    std::fs::write(&file, "one\n").unwrap();
    let before = std::fs::metadata(&file).unwrap();
    let birth = before.created().ok();
    let before = (before.ctime(), before.ctime_nsec());
    std::thread::sleep(std::time::Duration::from_millis(20));
    let restored = before_mtime(&file, "two\n");
    let after = std::fs::metadata(&file).unwrap();
    assert_eq!(after.len(), 4);
    assert_eq!(after.modified().unwrap(), restored);
    assert_ne!(
        (after.ctime(), after.ctime_nsec()),
        before,
        "a rewritten file kept its change time, so staging cannot see it"
    );
    // The stamp has to be the change time and not the birth time: `gix` fills
    // an index entry's `ctime` from `Metadata::created()`, which on APFS is the
    // birth time and does not move here. A platform where `MetadataExt::ctime`
    // answered with that same stamp would pass the assertion above by never
    // moving it, and staging would go blind exactly as it did on macOS.
    assert_eq!(
        after.created().ok(),
        birth,
        "the stamp moved on a rewrite without being replaced, so it is not the birth time"
    );
}

/// Rewrites `file` in place and puts its modification time back; returns the
/// restored time.
fn before_mtime(file: &Path, contents: &str) -> std::time::SystemTime {
    let mtime = std::fs::metadata(file).unwrap().modified().unwrap();
    std::fs::write(file, contents).unwrap();
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    mtime
}

#[test]
fn changed_paths_after_finds_a_same_size_write_that_restores_its_mtime() {
    let (root_dir, base) = root_repo();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "regenerated");
    let graft = GraftRepo::open(&dest).unwrap();
    assert_eq!(
        graft.changed_paths().unwrap(),
        Vec::<std::path::PathBuf>::new()
    );

    // A generator rewriting a tracked file in place: same length, and the
    // modification time put back, so nothing but the inode's change time says
    // it ran. Whether the plain stat comparison catches it depends on git's
    // racy window — on APFS it did not, which is what macOS CI caught — so the
    // assertion here is the one the landing relies on.
    let before = graft.change_times().unwrap();
    let file = dest.join("README.md");
    let original = std::fs::metadata(&file).unwrap();
    std::fs::write(&file, "222222").unwrap();
    assert_eq!(
        (original.len(), std::fs::metadata(&file).unwrap().len()),
        (6, 6),
        "the test needs the same length on both sides"
    );
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(original.modified().unwrap())
        .unwrap();

    assert_eq!(
        graft.changed_paths_after(Some(&before)).unwrap(),
        [Path::new("README.md")]
    );
}

#[test]
fn diffs_preserve_base_symlink_modes_and_unfiltered_targets() {
    let (root_dir, _) = root_repo();
    std::fs::write(
        root_dir.path().join(".gitattributes"),
        "filtered-link filter=rev\n",
    )
    .unwrap();
    git(root_dir.path(), &["config", "filter.rev.clean", "rev"]);
    git(root_dir.path(), &["config", "filter.rev.smudge", "rev"]);
    std::os::unix::fs::symlink("destination", root_dir.path().join("filtered-link")).unwrap();
    git(root_dir.path(), &["add", "-A"]);
    git(root_dir.path(), &["commit", "-qm", "add filtered symlink"]);
    let base = git(root_dir.path(), &["rev-parse", "HEAD"])
        .parse()
        .unwrap();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "modes");
    std::fs::remove_file(dest.join("filtered-link")).unwrap();
    std::fs::write(dest.join("filtered-link"), "regular").unwrap();
    let diffs = GraftRepo::open(&dest).unwrap().diff_since(&base).unwrap();
    let diff = diffs
        .iter()
        .find(|d| d.change.path == Path::new("filtered-link"))
        .unwrap();
    assert_eq!(diff.old_mode, Some(0o120_000));
    assert_eq!(diff.mode, 0o100_644);
    assert_eq!(diff.old.as_deref(), Some(b"destination".as_slice()));
    assert_eq!(diff.new.as_deref(), Some(b"regular".as_slice()));
}

#[test]
fn renders_unified_diffs() {
    let (root_dir, base) = root_repo();
    let (_home, dest, _) = make_graft(root_dir.path(), &base, "diffs");
    std::fs::write(dest.join("README.md"), "hello\nworld\n").unwrap();
    std::fs::write(dest.join("bin.dat"), [0u8, 1, 2]).unwrap();
    let diffs = GraftRepo::open(&dest).unwrap().diff_since(&base).unwrap();
    let text: String = diffs.iter().map(unified_diff).collect();
    assert!(text.contains("diff --git a/README.md b/README.md\n--- a/README.md\n+++ b/README.md\n@@ -1,1 +1,2 @@\n hello\n+world\n"), "{text}");
    assert!(
        text.contains("new file mode 100644\nBinary files /dev/null and b/bin.dat differ\n"),
        "{text}"
    );
}

#[test]
fn pins_keep_the_base_reachable() {
    let (root_dir, base) = root_repo();
    let root = Repo::discover(root_dir.path()).unwrap();
    let id = GraftId::from_bytes([5; 16]);
    assert_eq!(root.pinned(id).unwrap(), None);
    root.pin(id, &base, &name("p")).unwrap();
    assert_eq!(root.pinned(id).unwrap(), Some(base.clone()));
    assert_eq!(
        git(root_dir.path(), &["rev-parse", &format!("refs/graft/{id}")]),
        base.as_str()
    );
    root.unpin(id).unwrap();
    root.unpin(id).unwrap(); // idempotent
    assert_eq!(root.pinned(id).unwrap(), None);
}

#[test]
fn two_grafts_do_not_share_branch_locks() {
    let (root_dir, base) = root_repo();
    let (_h1, a, _) = make_graft(root_dir.path(), &base, "one");
    let (_h2, b, _) = make_graft(root_dir.path(), &base, "two");
    // Both can check out the same branch name Root has checked out.
    git(&a, &["checkout", "-q", "-b", "main"]);
    git(&b, &["checkout", "-q", "-b", "main"]);
    assert_eq!(
        git(root_dir.path(), &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    // Neither left anything in Root's worktree list.
    assert_eq!(
        git(root_dir.path(), &["worktree", "list"]).lines().count(),
        1
    );
}

/// The graft's index carries git's cache tree (`TREE` extension, ADR
/// 0012), and git agrees with it: `git write-tree` (which trusts it)
/// returns the base tree, and a commit made in the graft has the same tree
/// as the same change committed in a plain worktree. Names where git's tree
/// order differs from byte order (`a` against `a.b`, `a-b`, `a0`), a
/// submodule, a symlink and an executable are included.
#[test]
fn writes_a_cache_tree_that_git_agrees_with() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    for path in [
        "a/x.rs",
        "a/deep/y.rs",
        "a.b",
        "a-b/z.rs",
        "a0/w.rs",
        "b/c/d/e.rs",
        "top.txt",
    ] {
        let file = p.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("{path}\n")).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p.join("top.txt"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::os::unix::fs::symlink("a/x.rs", p.join("a/link")).unwrap();
    }
    git(p, &["add", "-A"]);
    // A submodule entry (gitlink) pointing at any commit id.
    git(
        p,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000,1111111111111111111111111111111111111111,a/sub",
        ],
    );
    git(p, &["commit", "-q", "-m", "base"]);
    let base: CommitId = git(p, &["rev-parse", "HEAD"]).parse().unwrap();
    let base_tree = git(p, &["rev-parse", "HEAD^{tree}"]);

    let (_home, dest, _) = make_graft(p, &base, "cache-tree");
    let index = std::fs::read(dest.join(".git/index")).unwrap();
    assert!(
        index.windows(4).any(|w| w == b"TREE"),
        "the graft index has no cache tree"
    );
    assert_eq!(git(&dest, &["write-tree"]), base_tree);
    assert_eq!(git(&dest, &["status", "--porcelain"]), "");
    git(&dest, &["fsck", "--no-progress"]);

    // The same change in the graft and in a worktree gives the same tree.
    let change = |w: &Path| {
        std::fs::write(w.join("a/deep/y.rs"), "changed\n").unwrap();
        std::fs::create_dir_all(w.join("a/new")).unwrap();
        std::fs::write(w.join("a/new/n.rs"), "new\n").unwrap();
        std::fs::remove_file(w.join("a-b/z.rs")).unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "-q", "-m", "change"]);
        git(w, &["rev-parse", "HEAD^{tree}"])
    };
    let graft_tree = change(&dest);
    let worktree = tempfile::tempdir().unwrap();
    let wt = worktree.path().join("wt");
    git(
        p,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt.to_str().unwrap(),
            "HEAD",
        ],
    );
    assert_eq!(graft_tree, change(&wt));
}
