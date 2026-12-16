//! Where `graft new` bases a graft, and what it says when that is not the
//! default branch (ADR 0073).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{git, graft};

/// A Root cloned from a bare `origin`, on `branch`, with `main` three
/// commits ahead of where `feat/weaver-interactions` forked.
struct Remote {
    home: tempfile::TempDir,
    dir: tempfile::TempDir,
}

impl Remote {
    /// `main` gains three commits after `feat/weaver-interactions` forks, so
    /// a graft cut from that branch is both ahead of and behind `main`.
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main", "seed"]);
        let seed = dir.path().join("seed");
        std::fs::write(seed.join("a.txt"), "a\n").unwrap();
        git(&seed, &["add", "a.txt"]);
        git(&seed, &["commit", "-q", "-m", "init"]);
        git(&seed, &["checkout", "-q", "-b", "feat/weaver-interactions"]);
        std::fs::write(seed.join("b.txt"), "b\n").unwrap();
        git(&seed, &["add", "b.txt"]);
        git(&seed, &["commit", "-q", "-m", "feat work"]);
        git(&seed, &["checkout", "-q", "main"]);
        for n in 1..=3 {
            std::fs::write(seed.join("a.txt"), format!("a{n}\n")).unwrap();
            git(&seed, &["commit", "-q", "-am", &format!("main {n}")]);
        }
        git(dir.path(), &["clone", "-q", "--bare", "seed", "origin.git"]);
        git(dir.path(), &["clone", "-q", "origin.git", "work"]);
        let s = Self { home, dir };
        s.init();
        s
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn git(&self, args: &[&str]) {
        git(&self.repo(), args);
    }

    fn init(&self) {
        self.cmd(&["init"]).assert().success();
    }

    fn cmd(&self, args: &[&str]) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.args(args).current_dir(self.repo());
        c
    }

    fn stderr(&self, args: &[&str]) -> String {
        let out = self.cmd(args).assert().success();
        String::from_utf8(out.get_output().stderr.clone()).unwrap()
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        let out = self.cmd(args).assert().success();
        serde_json::from_slice(&out.get_output().stdout).unwrap()
    }

    /// The graft `name`'s `graft ls --json` object.
    fn graft(&self, name: &str) -> serde_json::Value {
        let listing = self.json(&["ls", "--json"]);
        listing["grafts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["name"] == name)
            .unwrap_or_else(|| panic!("no graft {name} in {listing}"))
            .clone()
    }
}

/// Warnings about where a graft's base came from.
fn base_warnings(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter(|l| l.starts_with("graft: warning:") && l.contains("was cut from"))
        .map(str::to_owned)
        .collect()
}

fn config(home: &Path, text: &str) {
    std::fs::write(home.join("config.toml"), text).unwrap();
}

#[test]
fn a_graft_from_the_default_branch_says_nothing() {
    let s = Remote::new();
    s.git(&["checkout", "-q", "main"]);
    assert_eq!(
        base_warnings(&s.stderr(&["new", "w"])),
        Vec::<String>::new()
    );
    let g = s.graft("w");
    assert_eq!(g["base_ref"], "main");
    assert_eq!(g["default_branch"]["name"], "origin/main");
    assert_eq!(g["default_branch"]["behind"], 0);
    assert_eq!(g["default_branch"]["ahead"], 0);
}

/// Astrix: Root sat on `feat/weaver-interactions` while pull requests
/// target `main`, so every graft was cut from a stale feature branch and
/// nothing said so until a pull request was wrong.
#[test]
fn a_graft_from_a_stale_feature_branch_names_the_ref_and_the_distance() {
    let s = Remote::new();
    s.git(&["checkout", "-q", "feat/weaver-interactions"]);
    let warnings = base_warnings(&s.stderr(&["new", "w"]));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let w = &warnings[0];
    assert!(
        w.contains("graft w was cut from Root's HEAD on feat/weaver-interactions"),
        "{w}"
    );
    assert!(
        w.contains("1 commit ahead of and 3 commits behind origin/main"),
        "{w}"
    );
    assert!(w.contains("`graft new <name> --from origin/main`"), "{w}");
    assert!(w.contains("[new] from = \"origin/main\""), "{w}");
    let g = s.graft("w");
    assert_eq!(g["base_ref"], "feat/weaver-interactions");
    assert_eq!(g["default_branch"]["behind"], 3);
    assert_eq!(g["default_branch"]["ahead"], 1);
}

#[test]
fn a_detached_root_warns_without_naming_a_branch() {
    let s = Remote::new();
    s.git(&[
        "checkout",
        "-q",
        "--detach",
        "origin/feat/weaver-interactions",
    ]);
    let warnings = base_warnings(&s.stderr(&["new", "w"]));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("was cut from Root's HEAD (detached) at "),
        "{warnings:?}"
    );
    assert_eq!(s.graft("w")["base_ref"], "HEAD");
}

#[test]
fn an_explicit_from_is_never_warned_about() {
    let s = Remote::new();
    s.git(&["checkout", "-q", "feat/weaver-interactions"]);
    let stderr = s.stderr(&["new", "w", "--from", "origin/main"]);
    assert_eq!(base_warnings(&stderr), Vec::<String>::new(), "{stderr}");
    let g = s.graft("w");
    assert_eq!(g["base_ref"], "origin/main");
    assert_eq!(g["default_branch"]["behind"], 0);
    assert_eq!(g["default_branch"]["ahead"], 0);
}

/// `[new] from` bases every graft where it says, without a flag on each
/// call: the workaround Astrix briefed their agents to do by hand.
#[test]
fn the_config_default_bases_grafts_without_a_flag() {
    let s = Remote::new();
    config(s.home.path(), "[new]\nfrom = \"origin/main\"\n");
    s.git(&["checkout", "-q", "feat/weaver-interactions"]);
    let stderr = s.stderr(&["new", "w"]);
    assert_eq!(base_warnings(&stderr), Vec::<String>::new(), "{stderr}");
    let main = String::from_utf8(
        Command::new("git")
            .args(["rev-parse", "origin/main"])
            .current_dir(s.repo())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let g = s.graft("w");
    assert_eq!(g["base"], main.trim());
    assert_eq!(g["base_ref"], "origin/main");
}

#[test]
fn no_default_branch_is_no_warning() {
    // A repository with no remote and no main or master: nothing says which
    // branch is the default, so nothing is claimed about it.
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "feature"]);
    std::fs::write(repo.path().join("a.txt"), "a\n").unwrap();
    git(repo.path(), &["add", "a.txt"]);
    git(repo.path(), &["commit", "-q", "-m", "init"]);
    let run = |args: &[&str]| {
        let mut c = graft(home.path());
        c.args(args).current_dir(repo.path());
        c
    };
    run(&["init"]).assert().success();
    let out = run(&["new", "w"]).assert().success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert_eq!(base_warnings(&stderr), Vec::<String>::new(), "{stderr}");
    let out = run(&["ls", "--json"]).assert().success();
    let listing: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(
        listing["grafts"][0]["default_branch"],
        serde_json::Value::Null
    );
    assert_eq!(listing["grafts"][0]["base_ref"], "feature");
}

/// With no remote, the local `main` is the default branch: a graft of it
/// says nothing, and one cut from another branch is compared with it.
#[test]
fn a_local_main_is_the_default_branch_without_a_remote() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(repo.path().join("a.txt"), "a\n").unwrap();
    git(repo.path(), &["add", "a.txt"]);
    git(repo.path(), &["commit", "-q", "-m", "init"]);
    let run = |args: &[&str]| {
        let mut c = graft(home.path());
        c.args(args).current_dir(repo.path());
        c
    };
    run(&["init"]).assert().success();
    let out = run(&["new", "on-main"]).assert().success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert_eq!(base_warnings(&stderr), Vec::<String>::new(), "{stderr}");
    git(repo.path(), &["checkout", "-q", "-b", "topic"]);
    std::fs::write(repo.path().join("b.txt"), "b\n").unwrap();
    git(repo.path(), &["add", "b.txt"]);
    git(repo.path(), &["commit", "-q", "-m", "topic"]);
    let out = run(&["new", "on-topic"]).assert().success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    let warnings = base_warnings(&stderr);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("1 commit ahead of main"),
        "{warnings:?}"
    );
}
