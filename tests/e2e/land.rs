//! `graft land`: integrate, commit and push in one command (ADR 0058).
//!
//! Every fixture Root has a bare `origin` whose `main` it tracks, so a
//! landing's commit and its push can both be checked against something
//! outside Root.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{git, graft};

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
    remote: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = crate::git_repo();
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "-q", "--bare", "-b", "main", "."]);
        git(repo.path(), &["config", "user.name", "Graft Test"]);
        git(repo.path(), &["config", "user.email", "test@graft.invalid"]);
        git(
            repo.path(),
            &[
                "remote",
                "add",
                "origin",
                &remote.path().display().to_string(),
            ],
        );
        git(repo.path(), &["push", "-q", "-u", "origin", "main"]);
        let f = Self { home, repo, remote };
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

    /// Runs a graft command that must fail, returning stdout and stderr.
    fn fail(&self, args: &[&str]) -> (String, String) {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            !o.status.success(),
            "graft {args:?} should have failed: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        (
            String::from_utf8(o.stdout).unwrap(),
            String::from_utf8(o.stderr).unwrap(),
        )
    }

    fn new_graft(&self, name: &str) -> PathBuf {
        self.ok(&["new", name, "--backend", "reflink"]);
        PathBuf::from(self.ok(&["path", name]).trim())
    }

    fn head(&self) -> String {
        out(self.repo.path(), &["rev-parse", "HEAD"])
    }

    fn remote_head(&self) -> String {
        out(self.remote.path(), &["rev-parse", "main"])
    }

    /// A commit pushed to `origin/main` by someone else.
    fn advance_remote(&self) {
        let other = tempfile::tempdir().unwrap();
        let url = self.remote.path().display().to_string();
        git(
            other.path(),
            &["clone", "-q", &url, &other.path().display().to_string()],
        );
        git(other.path(), &["config", "user.name", "Other"]);
        git(
            other.path(),
            &["config", "user.email", "other@example.invalid"],
        );
        std::fs::write(other.path().join("theirs.txt"), "theirs\n").unwrap();
        git(other.path(), &["add", "theirs.txt"]);
        git(other.path(), &["commit", "-qm", "theirs"]);
        git(other.path(), &["push", "-q", "origin", "main"]);
    }
}

/// `git` in `dir`, returning stdout.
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
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn land_commits_names_the_graft_and_pushes() {
    let f = Fixture::new();
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    let report = f.ok(&["land", "grip"]);
    assert!(
        report.contains("land g1") || report.contains("land grip"),
        "{report}"
    );
    assert!(report.contains("integrate: grip → main"), "{report}");
    assert!(report.contains("push: origin/main now at"), "{report}");
    // The commit names the graft, and it is what was pushed.
    let subject = out(f.repo.path(), &["log", "-1", "--format=%s%n%b"]);
    assert!(subject.contains("chore: integrate graft grip"), "{subject}");
    assert!(subject.contains("Graft: grip "), "{subject}");
    assert_eq!(f.head(), f.remote_head());
    assert_eq!(crate::porcelain(f.repo.path()), "");
    assert_eq!(out(f.remote.path(), &["show", "main:grip.txt"]), "grip\n");
}

#[test]
fn land_with_nothing_to_land_commits_nothing() {
    let f = Fixture::new();
    f.new_graft("empty");
    let before = (f.head(), f.remote_head());
    let (stdout, _) = f.fail(&["land", "empty"]);
    assert!(stdout.contains("has nothing to land"), "{stdout}");
    assert_eq!((f.head(), f.remote_head()), before);
    assert_eq!(crate::porcelain(f.repo.path()), "");
}

#[test]
fn land_on_a_conflict_commits_and_pushes_nothing() {
    let f = Fixture::new();
    let one = f.new_graft("one");
    let two = f.new_graft("two");
    std::fs::write(one.join("README.md"), "one\n").unwrap();
    std::fs::write(two.join("README.md"), "two\n").unwrap();
    f.ok(&["land", "one"]);
    let before = (f.head(), f.remote_head());
    let (stdout, _) = f.fail(&["land", "two"]);
    assert!(stdout.contains("conflict"), "{stdout}");
    assert!(stdout.contains("was not updated"), "{stdout}");
    assert_eq!((f.head(), f.remote_head()), before);
    assert_eq!(crate::porcelain(f.repo.path()), "");
    assert_eq!(out(f.repo.path(), &["show", "main:README.md"]), "one\n");
}

#[test]
fn land_leaves_a_clean_state_when_the_push_is_rejected() {
    let f = Fixture::new();
    let dir = f.new_graft("late");
    std::fs::write(dir.join("late.txt"), "late\n").unwrap();
    f.advance_remote();
    let theirs = f.remote_head();
    let (stdout, stderr) = f.fail(&["land", "late"]);
    assert!(stdout.contains("push: rejected by origin/main"), "{stdout}");
    assert!(
        stderr.contains("has commits this branch does not"),
        "{stderr}"
    );
    assert!(stderr.contains("pull --rebase"), "{stderr}");
    // The landing is committed locally, the remote is untouched, and Root
    // holds nothing uncommitted.
    assert_ne!(f.head(), theirs);
    assert_eq!(out(f.repo.path(), &["show", "HEAD:late.txt"]), "late\n");
    assert_eq!(f.remote_head(), theirs);
    assert_eq!(crate::porcelain(f.repo.path()), "");
    // Re-running after reconciling lands again instead of failing.
    git(f.repo.path(), &["pull", "-q", "--rebase"]);
    let report = f.ok(&["land", "late"]);
    assert!(report.contains("push: origin/main now at"), "{report}");
    assert_eq!(f.head(), f.remote_head());
}

#[test]
fn land_without_an_upstream_lands_nothing() {
    let f = Fixture::new();
    git(f.repo.path(), &["remote", "remove", "origin"]);
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    let before = f.head();
    let (_, stderr) = f.fail(&["land", "grip"]);
    assert!(stderr.contains("no upstream"), "{stderr}");
    assert!(stderr.contains("--no-push"), "{stderr}");
    assert_eq!(f.head(), before);
    assert_eq!(crate::porcelain(f.repo.path()), "");
    // And it lands without pushing when asked to.
    let report = f.ok(&["land", "grip", "--no-push"]);
    assert!(report.contains("landed grip on main"), "{report}");
    assert!(!report.contains("push:"), "{report}");
    assert_ne!(f.head(), before);
}

#[test]
fn land_refuses_a_branch_root_does_not_have_checked_out() {
    let f = Fixture::new();
    git(f.repo.path(), &["branch", "elsewhere"]);
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    let before = f.head();
    let (_, stderr) = f.fail(&["land", "grip", "--onto", "elsewhere"]);
    assert!(stderr.contains("not elsewhere"), "{stderr}");
    assert_eq!(f.head(), before);
}

#[test]
fn land_keeps_another_threads_staged_work_out_of_its_commit() {
    let f = Fixture::new();
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    // Another thread's work, staged in Root and landed by nobody.
    std::fs::write(f.repo.path().join("theirs.txt"), "theirs\n").unwrap();
    git(f.repo.path(), &["add", "theirs.txt"]);
    let report = f.ok(&["land", "grip", "--allow-dirty"]);
    assert!(report.contains("push:"), "{report}");
    assert!(
        !out(f.repo.path(), &["show", "--name-only", "--format=", "HEAD"]).contains("theirs.txt"),
        "the landing's commit took the other thread's staged file"
    );
    assert_eq!(crate::porcelain(f.repo.path()), "A  theirs.txt\n");
}

#[test]
fn integrate_push_is_an_alias_for_land() {
    let f = Fixture::new();
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    let report = f.ok(&["integrate", "grip", "--push"]);
    assert!(report.contains("push: origin/main now at"), "{report}");
    assert_eq!(f.head(), f.remote_head());
    let dir = f.new_graft("second");
    std::fs::write(dir.join("second.txt"), "second\n").unwrap();
    let report = f.ok(&["integrate", "second", "--commit"]);
    assert!(!report.contains("push:"), "{report}");
    assert_ne!(f.head(), f.remote_head());
}

#[test]
fn integrate_reports_what_the_root_checkout_holds() {
    let f = Fixture::new();
    let dir = f.new_graft("grip");
    std::fs::write(dir.join("grip.txt"), "grip\n").unwrap();
    let report = f.ok(&["integrate", "grip", "--update-checkout", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["results"][0]["state"], "landed");
    assert_eq!(json["results"][0]["checkout"], "current");
    assert_eq!(f.head(), out(f.repo.path(), &["rev-parse", "HEAD"]));
}

/// `graft land` leaves the graft's stale tree where it was. Edits made there
/// after the push are in no commit, so `graft prune` names them and refuses
/// until `--discard` says to throw them away (GRAF-29, ADR 0060).
#[test]
fn prune_refuses_edits_left_in_a_landed_grafts_tree() {
    let f = Fixture::new();
    let dir = f.new_graft("api");
    std::fs::write(dir.join("README.md"), "hello\nlanded\n").unwrap();
    git(&dir, &["commit", "-qam", "landed"]);
    f.ok(&["land", "api"]);

    std::fs::write(dir.join("README.md"), "hello\nlanded\nlater\n").unwrap();
    std::fs::write(dir.join("scratch.txt"), "scratch\n").unwrap();
    let (stdout, stderr) = f.fail(&["prune", "api"]);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("has landed")
            && stderr.contains("uncommitted changes it did not land: README.md, scratch.txt"),
        "{stderr}"
    );
    assert!(stderr.contains("--discard"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(dir.join("README.md")).unwrap(),
        "hello\nlanded\nlater\n",
        "a refused prune touched the tree"
    );

    f.ok(&["prune", "api", "--discard"]);
    assert!(!dir.exists());
}

/// The `(path, status)` pairs `git diff --name-status` names between two
/// commits, with a typechange counted as a modification.
fn changed(dir: &Path, from: &str, to: &str) -> Vec<(String, String)> {
    let mut changes: Vec<(String, String)> =
        out(dir, &["diff", "--name-status", "--no-renames", from, to])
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

/// The landing `--json` reported, as `(path, status)`.
fn reported(json: &str) -> (Vec<(String, String)>, serde_json::Value) {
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
    (changes, v)
}

#[test]
fn land_reports_what_it_put_on_the_branch() {
    let f = Fixture::new();
    let one = f.new_graft("one");
    let two = f.new_graft("two");
    std::fs::write(one.join("added.txt"), "added\n").unwrap();
    std::fs::write(one.join("README.md"), "edited\n").unwrap();
    std::fs::remove_file(two.join("README.md")).unwrap();
    std::fs::write(two.join("two.txt"), "two\n").unwrap();
    let before = f.head().trim().to_owned();
    let report = f.ok(&["land", "one", "two", "--json"]);
    let (changes, v) = reported(&report);
    // The landing is what the branch gained, as git names it.
    let after = f.head().trim().to_owned();
    assert_eq!(changes, changed(f.repo.path(), &before, &after));
    let n = |letter: &str| changes.iter().filter(|c| c.1 == letter).count() as u64;
    assert_eq!(
        (
            v["landing"]["paths"].as_u64().unwrap(),
            v["landing"]["added"].as_u64().unwrap(),
            v["landing"]["modified"].as_u64().unwrap(),
            v["landing"]["deleted"].as_u64().unwrap(),
        ),
        (changes.len() as u64, n("A"), n("M"), n("D")),
        "{changes:?}"
    );
    // Each graft's own landing is reported too.
    for result in v["results"].as_array().unwrap() {
        assert!(
            result["landing"]["paths"].as_u64().unwrap() >= 1,
            "{result}"
        );
    }

    // The same counts in the human output.
    let dir = f.new_graft("three");
    std::fs::write(dir.join("three.txt"), "three\n").unwrap();
    let report = f.ok(&["land", "three"]);
    assert!(
        report.contains("landing: 1 path (1 added, 0 modified, 0 deleted)\n"),
        "{report}"
    );
}

#[test]
fn land_says_which_branch_it_chose_and_what_chose_it() {
    let f = Fixture::new();
    // Root has main checked out and graft.toml names no branch.
    let dir = f.new_graft("plain");
    std::fs::write(dir.join("plain.txt"), "plain\n").unwrap();
    let report = f.ok(&["land", "plain"]);
    assert!(
        report.starts_with("land plain → main (target from the branch Root has checked out)\n"),
        "{report}"
    );

    // `--onto` naming that same branch is reported as having chosen it.
    let dir = f.new_graft("named");
    std::fs::write(dir.join("named.txt"), "named\n").unwrap();
    let report = f.ok(&["land", "named", "--onto", "main"]);
    assert!(
        report.starts_with("land named → main (target from --onto)\n"),
        "{report}"
    );

    // And JSON carries the branch with where it came from.
    let dir = f.new_graft("json");
    std::fs::write(dir.join("json.txt"), "json\n").unwrap();
    let (_, v) = reported(&f.ok(&["land", "json", "--json"]));
    assert_eq!(v["branch"], "main", "{v}");
    assert_eq!(v["target_source"], "root_head", "{v}");
    let (_, v) = reported(&f.ok(&["land", "json", "--json", "--onto", "main"]));
    assert_eq!(v["target_source"], "onto", "{v}");
}

#[test]
fn land_reports_a_target_that_graft_toml_chose() {
    let f = Fixture::new();
    let dir = f.new_graft("gated");
    std::fs::write(dir.join("gated.txt"), "gated\n").unwrap();
    // graft.toml names main, which Root has checked out: the table decided.
    std::fs::write(
        f.repo.path().join("graft.toml"),
        "[integrate]\nbranch = \"main\"\n",
    )
    .unwrap();
    git(f.repo.path(), &["add", "-f", "graft.toml"]);
    git(f.repo.path(), &["commit", "-qm", "name the branch"]);
    let out = f.ok(&["land", "gated", "--no-push"]);
    assert!(out.starts_with("land gated → main"), "{out}");
    let line = out.lines().next().unwrap();
    assert!(line.contains("(target from [integrate] branch"), "{line}");
    let report = f.ok(&["land", "gated", "--json"]);
    let (_, v) = reported(&report);
    assert_eq!(v["target_source"], "integrate_branch", "{v}");
    assert_eq!(v["code"], "already_landed", "{v}");
}
