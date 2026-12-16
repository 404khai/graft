//! `graft materialize` and `graft import` (AGENTS.md Phase 16): a graft
//! written out, edited as plain files, and imported back gives exactly the
//! expected delta.

// Short names for the fixture, its grafts and the export directory.
#![allow(clippy::many_single_char_names)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{git, git_repo, graft};

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        let r = repo.path();
        git(r, &["config", "user.name", "Graft Test"]);
        git(r, &["config", "user.email", "test@graft.invalid"]);
        for (p, c) in [
            ("keep.txt", "keep\n"),
            ("edit.txt", "edit\n"),
            ("gone.txt", "gone\n"),
            ("script.sh", "echo hi\n"),
            ("dir/nested.txt", "nested\n"),
        ] {
            std::fs::create_dir_all(r.join(p).parent().unwrap()).unwrap();
            std::fs::write(r.join(p), c).unwrap();
        }
        std::fs::write(r.join(".gitignore"), "ignored/\n").unwrap();
        git(r, &["add", "-A"]);
        git(r, &["commit", "-qm", "files"]);
        let f = Self { home, repo };
        f.ok(&["init"]);
        f
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.current_dir(self.repo.path())
            .env_remove("GRAFT_FS")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            o.status.success(),
            "graft {args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }

    fn new_graft(&self, name: &str) -> PathBuf {
        self.ok(&["new", name, "--backend", "reflink"]);
        PathBuf::from(self.ok(&["path", name]).trim())
    }
}

/// `git status --porcelain` of a graft, sorted.
fn status(dir: &Path) -> Vec<String> {
    let o = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=all"])
        .current_dir(dir)
        .output()
        .unwrap();
    let mut v: Vec<String> = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    v.sort();
    v
}

#[test]
fn materialize_edit_and_import_round_trips() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "edited in the graft\n").unwrap();
    std::fs::write(a.join("new.txt"), "new\n").unwrap();
    std::fs::create_dir(a.join("ignored")).unwrap();
    std::fs::write(a.join("ignored/cache"), "not exported\n").unwrap();

    // Out: a plain directory with the graft's files, no .git, no ignored files.
    let out = tempfile::tempdir().unwrap();
    let d = out.path().join("export");
    f.ok(&["materialize", "a", "--dir", d.to_str().unwrap()]);
    assert_eq!(
        std::fs::read_to_string(d.join("edit.txt")).unwrap(),
        "edited in the graft\n"
    );
    assert_eq!(std::fs::read_to_string(d.join("new.txt")).unwrap(), "new\n");
    assert_eq!(
        std::fs::read_to_string(d.join("dir/nested.txt")).unwrap(),
        "nested\n"
    );
    assert!(!d.join(".git").exists() && !d.join("ignored").exists());

    // Edit it as plain files.
    std::fs::write(d.join("keep.txt"), "changed outside\n").unwrap();
    std::fs::remove_file(d.join("gone.txt")).unwrap();
    std::fs::create_dir(d.join("added")).unwrap();
    std::fs::write(d.join("added/file.txt"), "added\n").unwrap();
    std::fs::set_permissions(d.join("script.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("keep.txt", d.join("link")).unwrap();
    let expected = [
        " D gone.txt",
        " M edit.txt",
        " M keep.txt",
        " M script.sh",
        "?? added/file.txt",
        "?? link",
        "?? new.txt",
    ];

    // In: into a fresh graft, and back into the original.
    for (name, graft_dir) in [("b", f.new_graft("b")), ("a", a.clone())] {
        f.ok(&["import", name, "--dir", d.to_str().unwrap()]);
        assert_eq!(status(&graft_dir), expected, "graft {name}");
        assert_eq!(
            std::fs::read_to_string(graft_dir.join("keep.txt")).unwrap(),
            "changed outside\n"
        );
        assert_eq!(
            std::fs::read_link(graft_dir.join("link")).unwrap(),
            PathBuf::from("keep.txt")
        );
        let diff = f.ok(&["diff", name]);
        assert!(
            diff.contains("+changed outside") && diff.contains("-gone"),
            "{diff}"
        );
    }
    assert!(
        a.join("ignored/cache").exists(),
        "import touched an ignored file"
    );

    // Importing an unchanged export changes nothing.
    let again = out.path().join("again");
    f.ok(&["materialize", "a", "--dir", again.to_str().unwrap()]);
    assert!(
        f.ok(&["import", "a", "--dir", again.to_str().unwrap()])
            .contains("0 written, 0 removed")
    );

    // A branch carries the same tree, and imports to the same delta.
    f.ok(&["materialize", "a", "--branch", "exported"]);
    let o = Command::new("git")
        .args(["show", "exported:keep.txt"])
        .current_dir(f.repo.path())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "changed outside\n");
    let c = f.new_graft("c");
    f.ok(&["import", "c", "--branch", "exported"]);
    assert_eq!(status(&c), expected);
    let fsck = Command::new("git")
        .args(["fsck", "--strict"])
        .current_dir(f.repo.path())
        .status()
        .unwrap();
    assert!(fsck.success());
}

#[test]
fn materialize_never_overwrites() {
    let f = Fixture::new();
    f.new_graft("a");
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("precious"), "mine\n").unwrap();
    let o = f
        .cmd()
        .args(["materialize", "a", "--dir"])
        .arg(out.path())
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("never overwrites"));
    assert_eq!(
        std::fs::read_to_string(out.path().join("precious")).unwrap(),
        "mine\n"
    );
    f.ok(&["materialize", "a", "--branch", "x"]);
    let o = f
        .cmd()
        .args(["materialize", "a", "--branch", "x"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&o.stderr).contains("already exists"));
    assert!(
        !f.cmd()
            .args(["materialize", "a"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

/// `git` in `dir`, its trimmed stdout.
fn out(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    fn fails(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(!o.status.success(), "graft {args:?} succeeded");
        String::from_utf8(o.stderr).unwrap()
    }

    /// A bare repository set as Root's `origin`.
    fn origin(&self) -> tempfile::TempDir {
        let bare = tempfile::tempdir().unwrap();
        git(bare.path(), &["init", "-q", "--bare"]);
        git(
            self.repo.path(),
            &["remote", "add", "origin", bare.path().to_str().unwrap()],
        );
        bare
    }
}

#[test]
fn materialize_writes_the_message_trailers_and_author_given() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    f.ok(&[
        "materialize",
        "a",
        "--branch",
        "feat/a",
        "-m",
        "feat(edit): change edit.txt",
        "-m",
        "Why it changed.",
        "--trailer",
        "Co-Authored-By: Pair <pair@graft.invalid>",
        "--author",
        "Someone Else <else@graft.invalid>",
    ]);
    let r = f.repo.path();
    let msg = out(r, &["log", "-1", "--format=%B", "feat/a"]);
    let mut lines = msg.lines();
    assert_eq!(lines.next(), Some("feat(edit): change edit.txt"));
    assert_eq!(lines.next(), Some(""));
    assert_eq!(lines.next(), Some("Why it changed."));
    assert!(
        msg.contains("\n\nCo-Authored-By: Pair <pair@graft.invalid>\nGraft: a "),
        "{msg}"
    );
    assert_eq!(
        out(r, &["log", "-1", "--format=%an <%ae>", "feat/a"]),
        "Someone Else <else@graft.invalid>"
    );

    // A message file, without the Graft trailer.
    let file = f.repo.path().join(".git").join("msg");
    std::fs::write(&file, "docs: from a file\n").unwrap();
    f.ok(&[
        "materialize",
        "a",
        "--branch",
        "feat/b",
        "-F",
        file.to_str().unwrap(),
        "--no-graft-trailer",
    ]);
    assert_eq!(
        out(r, &["log", "-1", "--format=%B", "feat/b"]),
        "docs: from a file"
    );

    // Commit options need a branch.
    let d = tempfile::tempdir().unwrap();
    f.fails(&[
        "materialize",
        "a",
        "--dir",
        d.path().to_str().unwrap(),
        "-m",
        "x",
    ]);
}

#[test]
fn materialize_append_adds_only_new_work_to_the_branch() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    let r = f.repo.path();
    std::fs::write(a.join("edit.txt"), "first\n").unwrap();
    f.ok(&["materialize", "a", "--branch", "pr", "-m", "feat: first"]);
    let first = out(r, &["rev-parse", "pr"]);

    std::fs::write(a.join("new.txt"), "follow-up\n").unwrap();
    assert!(
        f.fails(&["materialize", "a", "--branch", "pr"])
            .contains("--append")
    );
    f.ok(&[
        "materialize",
        "a",
        "--branch",
        "pr",
        "--append",
        "-m",
        "fix: follow-up",
    ]);
    assert_eq!(out(r, &["rev-parse", "pr~1"]), first);
    assert_eq!(out(r, &["diff", "--name-only", "pr~1", "pr"]), "new.txt");
    assert_eq!(out(r, &["show", "pr:edit.txt"]), "first");

    // Nothing new: no commit.
    let tip = out(r, &["rev-parse", "pr"]);
    assert!(
        f.ok(&["materialize", "a", "--branch", "pr", "--append"])
            .contains("already has")
    );
    assert_eq!(out(r, &["rev-parse", "pr"]), tip);

    // Someone else's commit on the branch would be undone: refused.
    let other = tempfile::tempdir().unwrap();
    git(
        other.path(),
        &["clone", "-q", "-b", "pr", r.to_str().unwrap(), "."],
    );
    git(other.path(), &["config", "user.name", "Other"]);
    git(
        other.path(),
        &["config", "user.email", "other@graft.invalid"],
    );
    std::fs::write(other.path().join("keep.txt"), "theirs\n").unwrap();
    git(other.path(), &["commit", "-qam", "theirs"]);
    git(other.path(), &["push", "-q", "origin", "pr"]);
    std::fs::write(a.join("edit.txt"), "second\n").unwrap();
    let e = f.fails(&["materialize", "a", "--branch", "pr", "--append"]);
    assert!(e.contains("keep.txt") && e.contains("undo"), "{e}");

    // --append on a missing branch creates it; --parent builds on any commit.
    f.ok(&["materialize", "a", "--branch", "fresh", "--append"]);
    assert_eq!(
        out(r, &["rev-parse", "fresh~1"]),
        out(r, &["rev-parse", "HEAD"])
    );
    f.ok(&["materialize", "a", "--branch", "stacked", "--parent", "pr"]);
    assert_eq!(
        out(r, &["rev-parse", "stacked~1"]),
        out(r, &["rev-parse", "pr"])
    );
    assert_eq!(out(r, &["show", "stacked:edit.txt"]), "second");
}

#[test]
fn materialize_push_sends_the_branch_to_the_remote() {
    let f = Fixture::new();
    let bare = f.origin();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "pushed\n").unwrap();
    let o = f.ok(&["materialize", "a", "--branch", "pr", "--push"]);
    assert!(o.contains("Pushed pr to origin"), "{o}");
    assert_eq!(out(bare.path(), &["show", "pr:edit.txt"]), "pushed");

    std::fs::write(a.join("new.txt"), "more\n").unwrap();
    f.ok(&[
        "materialize",
        "a",
        "--branch",
        "pr",
        "--append",
        "--push",
        "origin",
    ]);
    assert_eq!(out(bare.path(), &["show", "pr:new.txt"]), "more");
    assert_eq!(
        out(bare.path(), &["rev-parse", "pr"]),
        out(f.repo.path(), &["rev-parse", "pr"])
    );

    // A failed push says the branch is in Root.
    std::fs::write(a.join("new.txt"), "again\n").unwrap();
    let e = f.fails(&["materialize", "a", "--branch", "other", "--push", "nowhere"]);
    assert!(
        e.contains("branch other") && e.contains("is in Root"),
        "{e}"
    );
    out(f.repo.path(), &["rev-parse", "other"]);
}

#[test]
fn prune_accepts_work_that_is_on_a_materialized_or_pushed_branch() {
    let f = Fixture::new();
    let r = f.repo.path();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "saved\n").unwrap();
    std::fs::write(a.join("new.txt"), "new\n").unwrap();

    // Not on any branch: refused, with materialize in the hint.
    let e = f.fails(&["prune", "a"]);
    assert!(
        e.contains("would lose") && e.contains("graft materialize a --branch"),
        "{e}"
    );

    // On a branch, but changed since: still refused.
    f.ok(&["materialize", "a", "--branch", "pr"]);
    std::fs::write(a.join("new.txt"), "changed after\n").unwrap();
    f.fails(&["prune", "a"]);
    f.ok(&["materialize", "a", "--branch", "pr", "--append"]);
    let o = f.ok(&["prune", "a"]);
    assert!(o.contains("its files are on branch pr"), "{o}");
    f.fails(&["path", "a"]);

    // Committed in the graft and pushed from Root: only the remote-tracking
    // branch has it once the local branch is gone.
    let _bare = f.origin();
    let b = f.new_graft("b");
    std::fs::write(b.join("keep.txt"), "kept\n").unwrap();
    git(&b, &["config", "user.name", "Graft Test"]);
    git(&b, &["config", "user.email", "test@graft.invalid"]);
    git(&b, &["commit", "-qam", "commit in the graft"]);
    f.ok(&["materialize", "b", "--branch", "pushed", "--push"]);
    git(r, &["branch", "-D", "pushed"]);
    let o = f.ok(&["prune", "b", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&o).unwrap();
    assert_eq!(v["pruned"], true);
    assert_eq!(v["saved_on"], "origin/pushed");
}

#[test]
fn materialize_append_refuses_to_drop_review_edits_to_the_same_file() {
    let f = Fixture::new();
    let r = f.repo.path();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "mine\n").unwrap();
    f.ok(&["materialize", "a", "--branch", "pr"]);

    // A reviewer changes a file the graft changed too.
    let other = tempfile::tempdir().unwrap();
    git(
        other.path(),
        &["clone", "-q", "-b", "pr", r.to_str().unwrap(), "."],
    );
    git(other.path(), &["config", "user.name", "Other"]);
    git(
        other.path(),
        &["config", "user.email", "other@graft.invalid"],
    );
    std::fs::write(other.path().join("edit.txt"), "mine\nreviewed\n").unwrap();
    git(other.path(), &["commit", "-qam", "review"]);
    git(other.path(), &["push", "-q", "origin", "pr"]);
    let reviewed = out(r, &["rev-parse", "pr"]);

    std::fs::write(a.join("edit.txt"), "mine, again\n").unwrap();
    let e = f.fails(&["materialize", "a", "--branch", "pr", "--append"]);
    assert!(
        e.contains("edit.txt") && e.contains("undo") && e.contains("--parent pr"),
        "{e}"
    );
    assert_eq!(out(r, &["rev-parse", "pr"]), reviewed);

    // Once the graft has the review edit, --parent builds on the branch.
    std::fs::write(a.join("edit.txt"), "mine\nreviewed\nmore\n").unwrap();
    f.ok(&["materialize", "a", "--branch", "pr", "--parent", "pr"]);
    assert_eq!(out(r, &["rev-parse", "pr~1"]), reviewed);
    assert_eq!(out(r, &["show", "pr:edit.txt"]), "mine\nreviewed\nmore");
}

#[test]
fn materialize_keeps_tracked_files_that_match_an_ignore_rule() {
    let f = Fixture::new();
    let r = f.repo.path();
    let a = f.new_graft("a");
    std::fs::create_dir_all(a.join("ignored")).unwrap();
    std::fs::write(a.join("ignored/forced.txt"), "tracked anyway\n").unwrap();
    git(&a, &["add", "-f", "ignored/forced.txt"]);
    f.ok(&["materialize", "a", "--branch", "pr"]);
    assert_eq!(out(r, &["show", "pr:ignored/forced.txt"]), "tracked anyway");
    f.ok(&["prune", "a"]);
}

#[test]
fn prune_refuses_staged_work_the_branch_does_not_have() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "staged\n").unwrap();
    git(&a, &["add", "edit.txt"]);
    std::fs::write(a.join("edit.txt"), "in the file\n").unwrap();
    f.ok(&["materialize", "a", "--branch", "pr"]);
    let e = f.fails(&["prune", "a"]);
    assert!(e.contains("would lose"), "{e}");
    git(&a, &["add", "edit.txt"]);
    f.ok(&["prune", "a"]);
}

#[test]
fn materialize_branch_is_the_tree_git_add_would_record() {
    let f = Fixture::new();
    let r = f.repo.path();
    let a = f.new_graft("a");
    // Changes of every shape a tree has to hold: a modification, an
    // addition in a new directory, a deletion, an executable, a symlink, a
    // directory that becomes a file and a file that becomes a directory.
    std::fs::write(a.join("edit.txt"), "edited in the graft\n").unwrap();
    std::fs::create_dir_all(a.join("new/deep")).unwrap();
    std::fs::write(a.join("new/deep/file.txt"), "new\n").unwrap();
    std::fs::remove_file(a.join("gone.txt")).unwrap();
    std::fs::write(a.join("run.sh"), "#!/bin/sh\necho run\n").unwrap();
    std::fs::set_permissions(a.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("edit.txt", a.join("link")).unwrap();
    std::fs::remove_file(a.join("dir/nested.txt")).unwrap();
    std::fs::remove_dir(a.join("dir")).unwrap();
    std::fs::write(a.join("dir"), "now a file\n").unwrap();
    std::fs::remove_file(a.join("keep.txt")).unwrap();
    std::fs::create_dir(a.join("keep.txt")).unwrap();
    std::fs::write(a.join("keep.txt/inside.txt"), "inside\n").unwrap();

    f.ok(&["materialize", "a", "--branch", "packed"]);
    let have = out(r, &["rev-parse", "packed^{tree}"]);

    // The same changes made in a plain checkout of the same base: what git
    // itself records for them.
    let wt = tempfile::tempdir().unwrap();
    let wt = wt.path();
    git(
        r,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt.to_str().unwrap(),
            "HEAD",
        ],
    );
    std::fs::write(wt.join("edit.txt"), "edited in the graft\n").unwrap();
    std::fs::create_dir_all(wt.join("new/deep")).unwrap();
    std::fs::write(wt.join("new/deep/file.txt"), "new\n").unwrap();
    std::fs::remove_file(wt.join("gone.txt")).unwrap();
    std::fs::write(wt.join("run.sh"), "#!/bin/sh\necho run\n").unwrap();
    std::fs::set_permissions(wt.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("edit.txt", wt.join("link")).unwrap();
    std::fs::remove_file(wt.join("dir/nested.txt")).unwrap();
    std::fs::remove_dir(wt.join("dir")).unwrap();
    std::fs::write(wt.join("dir"), "now a file\n").unwrap();
    std::fs::remove_file(wt.join("keep.txt")).unwrap();
    std::fs::create_dir(wt.join("keep.txt")).unwrap();
    std::fs::write(wt.join("keep.txt/inside.txt"), "inside\n").unwrap();
    git(wt, &["add", "-A"]);
    let want = out(wt, &["write-tree"]);
    git(r, &["worktree", "remove", "--force", wt.to_str().unwrap()]);

    assert_eq!(
        out(r, &["ls-tree", "-r", &have]),
        out(r, &["ls-tree", "-r", &want])
    );
    assert_eq!(have, want);
    // The branch is one commit on the graft's base, and every object it
    // names is intact.
    assert_eq!(
        out(r, &["rev-parse", "packed^"]),
        out(r, &["rev-parse", "HEAD"])
    );
    git(r, &["fsck", "--strict"]);
}

#[test]
fn materialize_refuses_root_s_checked_out_branch() {
    let f = Fixture::new();
    let r = f.repo.path();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    // Building on a branch Root has checked out would move it under Root's
    // working tree: refused, as `git push` into Root refuses it.
    let e = f.fails(&["materialize", "a", "--branch", "main", "--parent", "main"]);
    assert!(e.contains("checked out"), "{e}");
    // Root's branch did not move.
    assert_eq!(
        out(r, &["rev-parse", "main"]),
        out(r, &["rev-parse", "HEAD"])
    );
    assert_eq!(out(r, &["status", "--porcelain"]), "");
}

/// The `(path, status)` pairs `git diff --name-status` names between two
/// commits, with a typechange counted as a modification.
fn changed(dir: &Path, from: &str, to: &str) -> Vec<(String, String)> {
    let o = Command::new("git")
        .args(["diff", "--name-status", "--no-renames", from, to])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git diff: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let mut changes: Vec<(String, String)> = String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let (status, path) = line.split_once('\t').unwrap();
            let status = if status == "T" { "M" } else { status };
            (path.to_owned(), status.to_owned())
        })
        .collect();
    changes.sort();
    changes
}

/// The landing `graft materialize --json` reported, as `(path, status)`.
fn reported(json: &str) -> Vec<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    let mut changes: Vec<(String, String)> = v["landing"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["path"].as_str().unwrap().to_owned(),
                c["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    changes.sort();
    changes
}

/// The landing's counts, summed from the paths.
fn counted(changes: &[(String, String)]) -> (u64, u64, u64) {
    let n = |letter: &str| changes.iter().filter(|c| c.1 == letter).count() as u64;
    (n("A"), n("M"), n("D"))
}

#[test]
fn a_dry_run_names_exactly_the_paths_the_landing_writes() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    // Every kind of change a landing can carry, in one graft.
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    std::fs::remove_file(a.join("gone.txt")).unwrap();
    std::fs::write(a.join("new.txt"), "new\n").unwrap();
    std::fs::create_dir_all(a.join("added/deep")).unwrap();
    std::fs::write(a.join("added/deep/f.txt"), "deep\n").unwrap();
    std::fs::set_permissions(a.join("script.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("keep.txt", a.join("link")).unwrap();

    // A branch of its own, a commit appended to it, and a branch built on
    // a commit of Root that is not the graft's base.
    let base = out(f.repo.path(), &["rev-parse", "HEAD"]);
    let cases: [(&[&str], bool); 3] = [
        (&["--branch", "feat/dry"], false),
        (&["--branch", "feat/dry", "--append"], true),
        (
            &["--branch", "feat/parented", "--parent", base.as_str()],
            false,
        ),
    ];
    for (flags, append) in cases {
        if append {
            // An append lands only what changed since the branch's tip.
            std::fs::write(a.join("second.txt"), "second\n").unwrap();
        }
        let mut dry = vec!["materialize", "a"];
        dry.extend_from_slice(flags);
        dry.extend_from_slice(&["--dry-run", "--json"]);
        let predicted = reported(&f.ok(&dry));

        let mut real = vec!["materialize", "a"];
        real.extend_from_slice(flags);
        real.extend_from_slice(&["--json"]);
        let json = f.ok(&real);
        let landed = reported(&json);
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        let commit = report["commit"].as_str().unwrap().to_owned();
        let written = changed(f.repo.path(), &format!("{commit}^"), &commit);
        assert_eq!(
            predicted, written,
            "{flags:?}: the dry run named a different set than git wrote"
        );
        assert_eq!(landed, written, "{flags:?}: the report was not the landing");
        let (added, modified, deleted) = counted(&written);
        assert_eq!(
            (
                report["landing"]["paths"].as_u64().unwrap(),
                report["landing"]["added"].as_u64().unwrap(),
                report["landing"]["modified"].as_u64().unwrap(),
                report["landing"]["deleted"].as_u64().unwrap(),
            ),
            (written.len() as u64, added, modified, deleted),
            "{flags:?}: the counts were not the landing"
        );
    }
}

#[test]
fn a_landing_says_how_many_paths_it_wrote() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    std::fs::write(a.join("new.txt"), "new\n").unwrap();
    std::fs::remove_file(a.join("gone.txt")).unwrap();
    let out = f.ok(&["materialize", "a", "--branch", "feat/counted"]);
    assert!(
        out.contains("  landing: 3 paths (1 added, 1 modified, 1 deleted)\n"),
        "{out}"
    );
    // Appending one more change counts only that one.
    std::fs::write(a.join("more.txt"), "more\n").unwrap();
    let out = f.ok(&["materialize", "a", "--branch", "feat/counted", "--append"]);
    assert!(
        out.contains("  landing: 1 path (1 added, 0 modified, 0 deleted)\n"),
        "{out}"
    );
}

#[test]
fn a_dry_run_writes_nothing() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    let objects = || {
        let o = Command::new("git")
            .args(["count-objects", "-v"])
            .current_dir(f.repo.path())
            .output()
            .unwrap();
        String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .to_owned()
    };
    let before = (objects(), f.ok(&["ls", "--json"]));
    let out = f.ok(&["materialize", "a", "--branch", "feat/dry", "--dry-run"]);
    assert!(out.contains("Nothing was written"), "{out}");
    assert!(
        out.contains("1 path (0 added, 1 modified, 0 deleted)"),
        "{out}"
    );
    assert!(
        out.contains("  M  edit.txt"),
        "{out} human output lists the paths"
    );
    assert_eq!(
        (objects(), f.ok(&["ls", "--json"])),
        before,
        "the dry run wrote an object"
    );
    // No branch was made, so the same command can still make it.
    assert!(!f.ok(&["ls", "--json"]).contains("feat/dry"));
    f.ok(&["materialize", "a", "--branch", "feat/dry"]);
}

#[test]
fn materialize_reports_what_a_push_sends() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    let origin = f.origin();
    std::fs::write(a.join("edit.txt"), "edited\n").unwrap();
    let out = f.ok(&[
        "materialize",
        "a",
        "--branch",
        "feat/pushed",
        "--push",
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["pushed"], true);
    assert_eq!(v["landing"]["paths"], 1);
    assert_eq!(v["landing"]["modified"], 1);
    let pushed = Command::new("git")
        .args(["show", "--name-status", "--format=", "feat/pushed"])
        .current_dir(origin.path())
        .output()
        .unwrap();
    assert!(
        String::from_utf8(pushed.stdout)
            .unwrap()
            .contains("edit.txt")
    );
}
