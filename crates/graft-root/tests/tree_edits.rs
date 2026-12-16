//! `Repo::tree_with_edits` against the tree `git add` makes of the same
//! changes in a checkout, and `Repo::changes_with_edits` against the
//! `git diff --name-status` that committing that tree leaves behind.

// Fixture helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;

use graft_core::CommitId;
use graft_root::{Repo, TreeEdit};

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

/// A base commit with directories, files, an executable and a symlink.
fn base(attributes: Option<&str>) -> (tempfile::TempDir, CommitId) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(p.join("src/deep")).unwrap();
    std::fs::create_dir_all(p.join("docs")).unwrap();
    std::fs::write(p.join("README.md"), "hello\n").unwrap();
    std::fs::write(p.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(p.join("src/deep/mod.rs"), "// deep\n").unwrap();
    std::fs::write(p.join("docs/one.md"), "one\n").unwrap();
    std::fs::write(p.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    std::fs::set_permissions(
        p.join("run.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    std::os::unix::fs::symlink("README.md", p.join("link")).unwrap();
    if let Some(text) = attributes {
        std::fs::write(p.join(".gitattributes"), text).unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "base"]);
    let head = git(p, &["rev-parse", "HEAD"]).parse().unwrap();
    (dir, head)
}

/// Writes `edits` into a checkout of `commit` and returns the tree git
/// records for them.
fn git_tree(dir: &Path, commit: &CommitId, edits: &[TreeEdit]) -> String {
    let wt = tempfile::tempdir().unwrap();
    let wt = wt.path();
    git(
        dir,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            wt.to_str().unwrap(),
            commit.as_str(),
        ],
    );
    for edit in edits {
        let path = wt.join(&edit.path);
        // A path that turns from a directory into a file (or the reverse)
        // needs what is in the way gone first, as a person editing the
        // checkout would.
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path).unwrap(),
            Ok(_) => std::fs::remove_file(&path).unwrap(),
            Err(_) => {}
        }
        let Some(bytes) = &edit.content else {
            continue;
        };
        if let Some(parent) = path.parent() {
            for ancestor in parent.ancestors() {
                if !ancestor.starts_with(wt) || ancestor == wt {
                    break;
                }
                if std::fs::symlink_metadata(ancestor).is_ok_and(|m| !m.is_dir()) {
                    std::fs::remove_file(ancestor).unwrap();
                }
            }
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if edit.mode == 0o120_000 {
            std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(bytes.as_slice()), &path)
                .unwrap();
        } else {
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(
                &path,
                std::os::unix::fs::PermissionsExt::from_mode(edit.mode),
            )
            .unwrap();
        }
    }
    git(wt, &["add", "-A", "--force"]);
    let tree = git(wt, &["write-tree"]);
    git(
        dir,
        &["worktree", "remove", "--force", wt.to_str().unwrap()],
    );
    tree
}

use std::os::unix::ffi::OsStrExt as _;

fn file(path: &str, content: &str) -> TreeEdit {
    TreeEdit {
        path: path.into(),
        content: Some(content.as_bytes().to_vec()),
        mode: 0o100_644,
    }
}

#[test]
fn tree_with_edits_matches_git_add() {
    let (dir, commit) = base(None);
    let repo = Repo::discover(dir.path()).unwrap();
    let mut edits = vec![
        file("README.md", "hello again\n"),
        file("new/dir/file.txt", "new\n"),
        TreeEdit {
            path: "src/lib.rs".into(),
            content: None,
            mode: 0o100_644,
        },
        // A directory becomes a file, and a file becomes a directory.
        file("src", "now a file\n"),
        TreeEdit {
            path: "docs/one.md".into(),
            content: None,
            mode: 0o100_644,
        },
        file("docs/one.md/inside.txt", "inside\n"),
        TreeEdit {
            path: "chmod.sh".into(),
            content: Some(b"#!/bin/sh\n".to_vec()),
            mode: 0o100_755,
        },
        TreeEdit {
            path: "run.sh".into(),
            content: Some(b"#!/bin/sh\necho hi\n".to_vec()),
            mode: 0o100_644,
        },
        TreeEdit {
            path: "link2".into(),
            content: Some(b"src/deep/mod.rs".to_vec()),
            mode: 0o120_000,
        },
    ];
    // Deletions first, then additions and modifications, as a diff lists
    // them: `graft materialize` feeds them in path order.
    edits.sort_by(|a, b| a.path.cmp(&b.path));

    let want = git_tree(dir.path(), &commit, &edits);
    let have = repo.tree_with_edits(&commit, &edits).unwrap();
    // What the tree holds, for a failure that is a content change rather
    // than a hash difference.
    assert_eq!(
        git(dir.path(), &["ls-tree", "-r", &have]),
        git(dir.path(), &["ls-tree", "-r", &want])
    );
    assert_eq!(have, want);
    git(dir.path(), &["fsck", "--strict"]);
}

#[test]
fn tree_with_edits_applies_the_clean_filters_git_add_would() {
    // A repository that normalises CRLF on the way in: the blob git stores
    // is not the bytes in the working tree.
    let (dir, commit) = base(Some("* text=auto eol=crlf\n"));
    let repo = Repo::discover(dir.path()).unwrap();
    let mut edits = vec![TreeEdit {
        path: "crlf.txt".into(),
        content: Some(b"one\r\ntwo\r\n".to_vec()),
        mode: 0o100_644,
    }];
    edits.sort_by(|a, b| a.path.cmp(&b.path));

    let want = git_tree(dir.path(), &commit, &edits);
    let have = repo.tree_with_edits(&commit, &edits).unwrap();
    assert_eq!(
        have, want,
        "filters are applied the way git add applies them"
    );
    assert_eq!(
        git(dir.path(), &["cat-file", "-p", &format!("{have}:crlf.txt")]),
        "one\ntwo"
    );
}

#[test]
fn tree_with_edits_leaves_the_base_alone() {
    let (dir, commit) = base(None);
    let repo = Repo::discover(dir.path()).unwrap();
    let before = repo.tree_of(&commit).unwrap();
    let edits = [file("README.md", "changed\n")];
    let have = repo.tree_with_edits(&commit, &edits).unwrap();
    assert_ne!(have, before);
    assert_eq!(repo.tree_of(&commit).unwrap(), before);
    // Editing nothing gives the base tree back, without writing a new one.
    assert_eq!(repo.tree_with_edits(&commit, &[]).unwrap(), before);
}

/// The `(path, status letter)` pairs `git diff --name-status` names between
/// two commits, with a typechange counted as a modification.
fn statuses(dir: &Path, from: &str, to: &str) -> Vec<(String, char)> {
    git(dir, &["diff", "--name-status", "--no-renames", from, to])
        .lines()
        .map(|line| {
            let (status, path) = line.split_once('\t').unwrap();
            let status = match status {
                "T" => 'M',
                other => other.chars().next().unwrap(),
            };
            (path.to_owned(), status)
        })
        .collect()
}

/// The loose objects in `dir`: what a write to the object store adds to.
fn loose(dir: &Path) -> String {
    git(dir, &["count-objects", "-v"])
        .lines()
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn changes_with_edits_names_what_committing_the_tree_changes() {
    let (dir, commit) = base(None);
    let repo = Repo::discover(dir.path()).unwrap();
    let mut edits = vec![
        file("README.md", "hello again\n"),
        file("new/dir/file.txt", "new\n"),
        TreeEdit {
            path: "src/lib.rs".into(),
            content: None,
            mode: 0o100_644,
        },
        // A directory becomes a file, and a file becomes a directory.
        file("src", "now a file\n"),
        TreeEdit {
            path: "docs/one.md".into(),
            content: None,
            mode: 0o100_644,
        },
        file("docs/one.md/inside.txt", "inside\n"),
        TreeEdit {
            path: "chmod.sh".into(),
            content: Some(b"#!/bin/sh\n".to_vec()),
            mode: 0o100_755,
        },
        TreeEdit {
            path: "run.sh".into(),
            content: Some(b"#!/bin/sh\necho hi\n".to_vec()),
            mode: 0o100_644,
        },
        TreeEdit {
            path: "link2".into(),
            content: Some(b"src/deep/mod.rs".to_vec()),
            mode: 0o120_000,
        },
        // Touched, but the bytes are the ones already there.
        file("docs/one.md.not", "ignored\n"),
    ];
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    let before = loose(dir.path());

    let predicted: Vec<(String, char)> = repo
        .changes_with_edits(&commit, &commit, &edits)
        .unwrap()
        .into_iter()
        .map(|c| (c.path.display().to_string(), c.kind.code()))
        .collect();
    assert_eq!(loose(dir.path()), before, "a prediction wrote an object");

    let tree = repo.tree_with_edits(&commit, &edits).unwrap();
    let landed = git(
        dir.path(),
        &["commit-tree", &tree, "-p", commit.as_str(), "-m", "s"],
    );
    let mut written = statuses(dir.path(), commit.as_str(), &landed);
    let mut predicted = predicted;
    written.sort();
    predicted.sort();
    assert_eq!(predicted, written);
}

#[test]
fn a_change_the_clean_filters_erase_is_not_a_change() {
    // A repository that stores LF and checks CRLF out: an edit that only
    // turns the line endings back gives git the bytes it already has.
    let (dir, _) = base(Some("* text=auto eol=crlf\n"));
    let repo = Repo::discover(dir.path()).unwrap();
    std::fs::write(dir.path().join("stored.txt"), "one\ntwo\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "stored"]);
    let commit: CommitId = git(dir.path(), &["rev-parse", "HEAD"]).parse().unwrap();

    let edits = [file("stored.txt", "one\r\ntwo\r\n")];
    assert!(
        repo.changes_with_edits(&commit, &commit, &edits)
            .unwrap()
            .is_empty(),
        "the cleaned bytes are the ones the base already has"
    );
    let tree = repo.tree_with_edits(&commit, &edits).unwrap();
    assert_eq!(tree, repo.tree_of(&commit).unwrap());
}
