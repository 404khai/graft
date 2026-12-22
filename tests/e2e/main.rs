//! End-to-end tests: drive the `graft` binary as a user would.
//!
//! Every test points `$GRAFT_HOME` at a temporary directory; none may touch
//! the real one.

// Test helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used)]

mod adopt;
mod base_ref;
mod blueprints;
mod cli;
mod deps;
mod doctor;
mod exec;
mod fsck;
mod grafts;
mod integrate;
mod inuse;
mod land;
mod layers;
mod materialize;
mod mcp;
mod plan;
mod ports;
mod radar;
mod refs;
mod refusals;
mod repo_policy;
mod root;
mod run;
mod telemetry;
mod virtual_grafts;
mod worktrees;

use std::path::Path;

/// A `graft` command isolated from the caller's environment.
pub(crate) fn graft(home: &Path) -> assert_cmd::Command {
    let mut cmd = assert_cmd::Command::new(env!("CARGO_BIN_EXE_graft"));
    cmd.env("GRAFT_HOME", home).env_remove("GRAFT_LOG");
    cmd
}

/// A temporary directory that looks like the top of a git repository.
pub(crate) fn fake_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    dir
}

/// Runs `git` for fixture setup, isolated from the user's git config.
pub(crate) fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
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
}

/// Whether the filesystem holding `dir` can reflink, as `graft doctor`
/// reports it for that directory.
pub(crate) fn reflinks_here(home: &Path, dir: &Path) -> bool {
    let out = graft(home)
        .arg("doctor")
        .arg(dir)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with("reflink"))
        .unwrap_or_else(|| panic!("no reflink line in:\n{text}"));
    !line.contains("not supported")
}

/// `git status --porcelain` in `dir`, without the untracked `graft.toml`
/// that `graft init` leaves behind: it is Graft's own template, not the
/// work a test is checking for. A tracked or modified `graft.toml` still
/// shows.
pub(crate) fn porcelain(dir: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git status --porcelain in {}",
        dir.display()
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let kept: Vec<&str> = text.lines().filter(|l| *l != "?? graft.toml").collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("{}\n", kept.join("\n"))
    }
}

/// A real git repository with one commit.
pub(crate) fn git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("README.md"), "hello\n").unwrap();
    git(dir.path(), &["add", "README.md"]);
    git(dir.path(), &["commit", "-q", "-m", "first"]);
    dir
}
