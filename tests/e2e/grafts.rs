//! `graft new`, `ls`, `path`, `status`, `diff` and `prune`.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use graft_core::GraftHome;
use predicates::prelude::*;

use crate::{git, git_repo, graft};

struct Setup {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        std::fs::create_dir(repo.path().join("src")).unwrap();
        std::fs::write(repo.path().join("src/lib.rs"), "pub fn a() {}\n").unwrap();
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-q", "-m", "src"]);
        let s = Self { home, repo };
        s.run(&["init"]).success();
        s
    }

    fn cmd(&self, args: &[&str]) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.args(args).current_dir(self.repo.path());
        c
    }

    fn run(&self, args: &[&str]) -> assert_cmd::assert::Assert {
        self.cmd(args).assert()
    }

    fn stdout(&self, args: &[&str]) -> String {
        String::from_utf8(self.run(args).success().get_output().stdout.clone()).unwrap()
    }

    fn path(&self, name: &str) -> PathBuf {
        PathBuf::from(self.stdout(&["path", name]).trim_end())
    }

    fn store(&self) -> graft_store::Store {
        let home = GraftHome::from_path(self.home.path()).unwrap();
        let mut roots = graft_store::registry::list_roots(&home).unwrap();
        assert_eq!(roots.len(), 1);
        roots.pop().unwrap().1
    }
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn new_creates_a_clean_working_tree() {
    let s = Setup::new();
    let out = s.stdout(&["new", "auth"]);
    assert!(out.starts_with("Created graft auth at "), "{out}");
    let path = s.path("auth");
    assert!(
        path.starts_with(s.home.path().canonicalize().unwrap()) || path.starts_with(s.home.path())
    );
    assert_eq!(
        std::fs::read_to_string(path.join("src/lib.rs")).unwrap(),
        "pub fn a() {}\n"
    );
    assert_eq!(git_out(&path, &["status", "--porcelain"]), "");
    let ls = s.stdout(&["ls"]);
    assert!(ls.lines().next().unwrap().starts_with("NAME  BASE"), "{ls}");
    assert!(ls.lines().nth(1).unwrap().contains(" live "), "{ls}");
}

#[test]
fn new_warns_when_the_graft_path_contains_a_space() {
    let base = tempfile::tempdir().unwrap();
    let home = base.path().join("home with space");
    let repo = git_repo();
    graft(&home)
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let out = graft(&home)
        .args(["new", "spaced"])
        .current_dir(repo.path())
        .assert()
        .success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(
        stderr.contains("this graft's path contains a space") && stderr.contains("GRAFT_HOME"),
        "{stderr}"
    );
    let quiet = tempfile::tempdir().unwrap();
    graft(quiet.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let out = graft(quiet.path())
        .args(["new", "plain"])
        .current_dir(repo.path())
        .assert()
        .success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    assert!(!stderr.contains("contains a space"), "{stderr}");
}

#[test]
fn ls_reports_creating_without_measuring_an_incomplete_graft() {
    let s = Setup::new();
    let repo = graft_root::Repo::discover(s.repo.path()).unwrap();
    let head = repo.head_commit().unwrap();
    s.store()
        .create_graft(
            &"pending".parse().unwrap(),
            &head,
            graft_core::BackendKind::Reflink,
        )
        .unwrap();
    let path = s.path("pending");
    assert!(!path.exists());

    // The record is visible both before checkout and while the path is
    // being populated. Neither state is ready for a Git or disk probe.
    for checkout_exists in [false, true] {
        if checkout_exists {
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("partial"), "still copying\n").unwrap();
        }
        s.run(&["ls"])
            .success()
            .stdout(predicate::str::contains("created"))
            .stdout(predicate::str::contains("creating"))
            .stderr(predicate::str::is_empty());
        for args in [&["ls", "--json"][..], &["ls", "--json", "--no-disk"]] {
            let out = s.stdout(args);
            let report: serde_json::Value = serde_json::from_str(&out).unwrap();
            let row = &report["grafts"][0];
            assert_eq!(row["state"], "created", "{row}");
            assert!(row["changed"].is_null(), "{row}");
            assert!(row["disk_bytes"].is_null(), "{row}");
            assert_eq!(row["note"], "creating", "{row}");
            assert_eq!(row["stale"], false, "{row}");
            assert!(row["branch"].is_null(), "{row}");
            assert!(row["head"].is_null(), "{row}");
            assert!(row["ahead"].is_null(), "{row}");
        }
    }
}

#[test]
fn new_from_a_ref() {
    let s = Setup::new();
    let first = git_out(s.repo.path(), &["rev-parse", "HEAD~1"]);
    s.run(&["new", "old", "--from", "HEAD~1"]).success();
    let path = s.path("old");
    assert_eq!(git_out(&path, &["rev-parse", "HEAD"]), first);
    assert!(!path.join("src").exists());
    s.run(&["new", "bad", "--from", "no-such-ref"])
        .failure()
        .stderr(predicate::str::contains("cannot resolve \"no-such-ref\""));
}

#[test]
fn new_validates_and_reserves_names() {
    let s = Setup::new();
    s.run(&["new", "Auth"])
        .failure()
        .stderr(predicate::str::contains("invalid graft name \"Auth\""));
    // A name that cannot work says which rule it broke and which name would
    // work, derived from what was typed.
    for command in ["new", "prune", "path"] {
        s.run(&[command, "release-v0.1.0"])
            .failure()
            .stderr(predicate::str::contains(
                "may only contain lowercase letters, digits and hyphens, and a dot becomes a \
                 hyphen: try \"release-v0-1-0\"",
            ));
    }
    s.run(&["new", "auth"]).success();
    s.run(&["new", "auth"])
        .failure()
        .stderr(predicate::str::contains(
            "a graft named auth already exists",
        ));
    assert_eq!(s.store().grafts().unwrap().len(), 1);
}

#[test]
fn new_requires_a_registered_root() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .args(["new", "x"])
        .current_dir(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "is a git repository but not a Root; run `graft init` to register it as a Root",
        ));
}

/// AGENTS.md Phase 2: two grafts can be created, edited and pruned
/// independently.
#[test]
fn two_grafts_are_independent() {
    let s = Setup::new();
    s.run(&["new", "one"]).success();
    s.run(&["new", "two"]).success();
    let (one, two) = (s.path("one"), s.path("two"));
    std::fs::write(one.join("README.md"), "from one\n").unwrap();
    std::fs::write(two.join("two.txt"), "two\n").unwrap();

    assert_eq!(
        std::fs::read_to_string(two.join("README.md")).unwrap(),
        "hello\n"
    );
    assert_eq!(
        std::fs::read_to_string(s.repo.path().join("README.md")).unwrap(),
        "hello\n"
    );
    let status = s.stdout(&["status"]);
    assert!(
        status.contains("graft one (live)") && status.contains("  M README.md"),
        "{status}"
    );
    assert!(
        status.contains("graft two (live)") && status.contains("  A two.txt"),
        "{status}"
    );

    s.run(&["prune", "one", "--force"]).success();
    assert!(!one.exists());
    assert_eq!(
        std::fs::read_to_string(two.join("two.txt")).unwrap(),
        "two\n"
    );
    s.run(&["prune", "two", "--force"]).success();
    assert!(!two.exists());
}

/// AGENTS.md Phase 2: a graft never shares a git branch lock with Root or
/// another graft.
#[test]
fn grafts_do_not_take_branch_locks() {
    let s = Setup::new();
    s.run(&["new", "one"]).success();
    s.run(&["new", "two"]).success();
    let (one, two) = (s.path("one"), s.path("two"));
    // Root has `main` checked out; both grafts may check out `main` too.
    for g in [&one, &two] {
        git(g, &["checkout", "-q", "-b", "main"]);
        std::fs::write(g.join("f.txt"), "x").unwrap();
        git(g, &["add", "f.txt"]);
        git(g, &["commit", "-q", "-m", "on main"]);
    }
    assert_eq!(
        git_out(s.repo.path(), &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    // Root's branches and worktree list are untouched.
    assert_eq!(
        git_out(s.repo.path(), &["branch", "--format=%(refname)"]).trim(),
        "refs/heads/main"
    );
    assert_eq!(
        git_out(s.repo.path(), &["worktree", "list"])
            .lines()
            .count(),
        1
    );
    // Root can still switch branches freely.
    git(s.repo.path(), &["checkout", "-q", "-b", "other"]);
}

/// AGENTS.md Phase 2: prune leaves no files, mounts or DB rows behind.
#[test]
fn prune_leaves_nothing_behind() {
    let s = Setup::new();
    s.run(&["new", "gone"]).success();
    let path = s.path("gone");
    let id = s.store().grafts().unwrap()[0].id;
    assert_eq!(
        git_out(
            s.repo.path(),
            &["for-each-ref", "--format=%(refname)", "refs/graft"]
        )
        .trim(),
        format!("refs/graft/{id}")
    );
    std::fs::write(path.join("scratch"), "x").unwrap();
    s.run(&["prune", "gone", "--force"])
        .success()
        .stdout("Pruned graft gone\n");

    assert!(!path.exists(), "working tree left behind");
    // The tree was moved aside and is deleted in the background.
    let mounts = path.parent().unwrap();
    assert!(
        empties(mounts),
        "mounts dir not empty: {:?}",
        entries(mounts)
    );
    assert!(
        s.store().grafts().unwrap().is_empty(),
        "DB rows left behind"
    );
    assert_eq!(
        git_out(s.repo.path(), &["for-each-ref", "refs/graft"]),
        "",
        "pin ref left behind"
    );
    s.run(&["ls"])
        .success()
        .stdout(predicate::str::contains("No grafts"));
    s.run(&["prune", "gone"])
        .failure()
        .stderr(predicate::str::contains("no graft named gone"));
}

fn entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

/// Whether `dir` becomes empty within 20 s.
fn empties(dir: &Path) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if entries(dir).is_empty() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

/// `--wait` deletes before returning; the name is free again at once.
#[test]
fn prune_wait_deletes_before_returning_and_frees_the_name() {
    let s = Setup::new();
    s.run(&["new", "w"]).success();
    let path = s.path("w");
    std::fs::create_dir_all(path.join("target/debug")).unwrap();
    for i in 0..200 {
        std::fs::write(path.join(format!("target/debug/f{i}")), "x").unwrap();
    }
    s.run(&["prune", "w", "--force", "--wait"]).success();
    assert_eq!(entries(path.parent().unwrap()), Vec::<String>::new());
    s.run(&["new", "w"]).success();
    s.run(&["prune", "w"]).success();
    s.run(&["new", "w"]).success();
    assert!(s.path("w").join("src/lib.rs").exists());
}

/// A background delete that never ran (here: a retired tree planted by
/// hand) is finished by `graft gc`, which only touches `.trash-*` entries.
#[test]
fn gc_finishes_an_interrupted_prune() {
    let s = Setup::new();
    s.run(&["new", "keep"]).success();
    let mounts = s.path("keep").parent().unwrap().to_owned();
    let left = mounts.join(".trash-00000000000000000000000000000000");
    std::fs::create_dir_all(left.join("a/b")).unwrap();
    std::fs::write(left.join("a/b/c"), "x").unwrap();
    s.run(&["gc"])
        .success()
        .stdout(predicate::str::contains("Removed 1 pruned working tree(s)"));
    assert!(!left.exists());
    assert_eq!(entries(&mounts), ["keep"]);
}

#[test]
fn ls_no_disk_skips_measuring() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let ls = s.stdout(&["ls", "--no-disk"]);
    let row = ls.lines().nth(1).unwrap();
    let cells: Vec<&str> = row.split_whitespace().collect();
    assert_eq!(cells[4], "-", "DISK is not measured: {ls}");
    let v: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    assert!(v["grafts"][0]["disk_bytes"].is_null(), "{v}");
    assert_eq!(v["grafts"][0]["note"], "disk not measured", "{v}");
    let v: serde_json::Value = serde_json::from_str(&s.stdout(&["ls", "--json"])).unwrap();
    assert!(v["grafts"][0]["disk_bytes"].is_u64(), "{v}");
}

/// `graft ls --json` carries what an orchestration agent polls: each
/// graft's branch and HEAD, commits ahead of each base, and whether its
/// files are reachable.
#[test]
fn ls_json_reports_head_ahead_and_staleness() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    s.run(&["new", "gone"]).success();
    let a = s.path("a");
    git(&a, &["checkout", "-q", "-b", "work"]);
    std::fs::write(a.join("src/lib.rs"), "pub fn b() {}\n").unwrap();
    git(&a, &["commit", "-qam", "feat: b"]);
    let head = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    let base = git_out(&a, &["rev-parse", "HEAD~1"]).trim().to_owned();
    std::fs::remove_dir_all(s.path("gone")).unwrap();

    let v: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    let row = v["grafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "a")
        .unwrap();
    assert_eq!(row["branch"], "work", "{row}");
    assert_eq!(row["head"], head.as_str(), "{row}");
    assert_eq!(row["base"], base.as_str(), "{row}");
    assert_eq!(row["recorded_base"], base.as_str(), "{row}");
    assert_eq!(row["published_on"], serde_json::Value::Null, "{row}");
    assert_eq!(row["ahead"], 1, "{row}");
    assert_eq!(row["ahead_of_recorded"], 1, "{row}");
    assert_eq!(row["stale"], false, "{row}");

    // A detached HEAD has no branch; its commit still counts.
    git(&a, &["checkout", "-q", "--detach"]);
    let v: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    let row = &v["grafts"][0];
    assert_eq!(row["branch"], serde_json::Value::Null, "{row}");
    assert_eq!(row["head"], head.as_str(), "{row}");

    // A graft whose record says live but whose files are gone is stale,
    // and git facts about it are unknown rather than made up.
    let row = v["grafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "gone")
        .unwrap();
    assert_eq!(row["state"], "live", "{row}");
    assert_eq!(row["stale"], true, "{row}");
    assert_eq!(row["note"], "missing", "{row}");
    assert_eq!(row["branch"], serde_json::Value::Null, "{row}");
    assert_eq!(row["head"], serde_json::Value::Null, "{row}");
    assert_eq!(row["ahead"], serde_json::Value::Null, "{row}");
}

/// `graft ls` names the ref that published a graft's base, as `graft
/// status` does, once HEAD's ancestry reaches a published commit.
#[test]
fn ls_json_names_the_published_base() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(a.join("docs.md"), "docs\n").unwrap();
    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "docs"]);
    let head = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&a, &["update-ref", "refs/remotes/origin/docs", &head]);

    let v: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    let row = &v["grafts"][0];
    assert_eq!(row["base"], head.as_str(), "{row}");
    assert_eq!(row["recorded_base"], base.as_str(), "{row}");
    assert_eq!(row["published_on"], "origin/docs", "{row}");
    assert_eq!(row["ahead"], 0, "{row}");
    assert_eq!(row["ahead_of_recorded"], 1, "{row}");
}

/// `--clone-ignored` brings Root's ignored build outputs into a new graft
/// as they are, with no build; they stay private and never block prune.
#[test]
fn clone_ignored_brings_roots_build_outputs() {
    let s = Setup::new();
    let r = s.repo.path();
    std::fs::write(r.join(".gitignore"), "/target/\nweb/node_modules\n").unwrap();
    git(r, &["add", ".gitignore"]);
    git(r, &["commit", "-qm", "ignore"]);
    std::fs::create_dir_all(r.join("target/debug/deps")).unwrap();
    std::fs::write(r.join("target/debug/deps/app"), "binary").unwrap();
    std::fs::create_dir_all(r.join("web/node_modules/left-pad")).unwrap();
    std::fs::write(
        r.join("web/node_modules/left-pad/index.js"),
        "module.exports = 1\n",
    )
    .unwrap();

    let out = s.stdout(&[
        "new",
        "a",
        "--clone-ignored",
        "target,web/node_modules/",
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["cloned"][0]["path"], "target", "{v}");
    assert_eq!(v["cloned"][1]["path"], "web/node_modules", "{v}");
    let total =
        v["cloned"][0]["reflinked"].as_u64().unwrap() + v["cloned"][0]["copied"].as_u64().unwrap();
    assert_eq!(total, 1, "{v}");
    let a = s.path("a");
    assert_eq!(
        std::fs::read_to_string(a.join("target/debug/deps/app")).unwrap(),
        "binary"
    );
    assert!(a.join("web/node_modules/left-pad/index.js").is_file());

    // Private: a write in the graft does not reach Root.
    std::fs::write(a.join("target/debug/deps/app"), "rebuilt").unwrap();
    assert_eq!(
        std::fs::read_to_string(r.join("target/debug/deps/app")).unwrap(),
        "binary"
    );
    // Ignored, so not a change and no reason to refuse prune.
    let status = s.stdout(&["status", "a"]);
    assert!(
        status.contains("nothing committed yet; working tree clean"),
        "{status}"
    );
    s.run(&["prune", "a"]).success();
    assert!(
        r.join("target/debug/deps/app").is_file(),
        "prune touched Root"
    );
}

#[test]
fn clone_ignored_refuses_what_it_should_not_copy() {
    let s = Setup::new();
    let r = s.repo.path();
    std::fs::write(r.join(".gitignore"), "/out\n/link\n").unwrap();
    git(r, &["add", ".gitignore"]);
    git(r, &["commit", "-qm", "ignore"]);
    std::fs::create_dir_all(r.join("out/x")).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), r.join("link")).unwrap();
    for (arg, needle) in [
        ("src", "not ignored by git"),
        ("missing", "not in Root's working tree"),
        ("../etc", "must not contain . or .."),
        ("/etc", "must be relative"),
        (".git", "inside .git"),
        ("link", "not a directory"),
        ("out,out/x", "inside out"),
    ] {
        s.run(&["new", "x", "--clone-ignored", arg])
            .failure()
            .stderr(predicate::str::contains(needle));
    }
    // Nothing was created by any refused call.
    s.run(&["ls"])
        .success()
        .stdout(predicate::str::contains("No grafts"));
    s.run(&["new", "x", "--clone-ignored", "out", "--backend", "fuse"])
        .failure()
        .stderr(predicate::str::contains("needs a reflink graft"));
}

#[test]
fn prune_refuses_uncommitted_and_unintegrated_work() {
    let s = Setup::new();
    s.run(&["new", "work"]).success();
    let path = s.path("work");

    std::fs::write(path.join("README.md"), "edited\n").unwrap();
    s.run(&["prune", "work"])
        .failure()
        .stderr(predicate::str::contains("uncommitted changes: README.md"))
        .stderr(predicate::str::contains("--force"));

    git(&path, &["commit", "-q", "-am", "edit"]);
    s.run(&["prune", "work"])
        .failure()
        .stderr(predicate::str::contains("is not in Root"));
    assert!(path.exists(), "a refused prune must not touch anything");

    s.run(&["prune", "work", "--force"]).success();
    assert!(!path.exists());
}

#[test]
fn prune_allows_work_that_root_already_has() {
    let s = Setup::new();
    s.run(&["new", "landed"]).success();
    let path = s.path("landed");
    std::fs::write(path.join("README.md"), "landed\n").unwrap();
    git(&path, &["commit", "-q", "-am", "land"]);
    git(
        s.repo.path(),
        &["fetch", "-q", path.to_str().unwrap(), "graft/landed"],
    );
    s.run(&["prune", "landed"]).success();
}

/// Every file under `dir`, its name and a hash of its bytes: a whole
/// directory's fingerprint, to say that nothing changed. Files only: a
/// refused prune builds a scratch checkout under `$GRAFT_HOME` to see
/// whether a branch already saves the work, and removes it again, so the
/// only thing either leaves is its empty parent directory.
fn fingerprint(dir: &Path) -> Vec<String> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash as _, Hasher as _};

    fn walk(dir: &Path, base: &Path, into: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let shown = path.strip_prefix(base).unwrap().display().to_string();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path).unwrap();
                into.push(format!("{shown} -> {}", target.display()));
            } else if meta.is_dir() {
                walk(&path, base, into);
            } else {
                let mut hasher = DefaultHasher::new();
                std::fs::read(&path).unwrap().hash(&mut hasher);
                into.push(format!("{shown} {:016x}", hasher.finish()));
            }
        }
    }

    let mut found = Vec::new();
    walk(dir, dir, &mut found);
    found.sort();
    found
}

/// `graft prune --dry-run` decides what a prune would do — including whose
/// work it would lose — and changes nothing: not a file in a graft, not a
/// record in the store.
#[test]
fn prune_dry_run_decides_without_touching_anything() {
    let s = Setup::new();
    s.run(&["new", "clean"]).success();
    s.run(&["new", "dirty"]).success();
    let clean = s.path("clean");
    let dirty = s.path("dirty");
    std::fs::write(dirty.join("README.md"), "edited\n").unwrap();
    let records = s.store().grafts().unwrap();
    let before = fingerprint(s.home.path());
    let root_before = fingerprint(s.repo.path());

    s.run(&["prune", "clean", "dirty", "--dry-run"])
        .failure()
        .stdout(predicate::str::contains("would prune"))
        .stdout(predicate::str::contains("would refuse"))
        .stdout(predicate::str::contains("clean"))
        .stdout(predicate::str::contains("uncommitted changes: README.md"))
        .stdout(predicate::str::contains("frees "))
        .stdout(predicate::str::contains(
            "shared with Root and the layer cache",
        ))
        .stdout(predicate::str::contains(
            "Nothing was moved, deleted or recorded (dry run).",
        ));

    assert_eq!(before, fingerprint(s.home.path()), "a dry run touched home");
    assert_eq!(
        root_before,
        fingerprint(s.repo.path()),
        "a dry run touched Root"
    );
    assert_eq!(
        records,
        s.store().grafts().unwrap(),
        "a dry run wrote a record"
    );
    assert!(clean.is_dir() && dirty.is_dir(), "a dry run removed a tree");
    // And both are still listed, exactly as before.
    let ls = s.stdout(&["ls"]);
    assert!(ls.contains("clean") && ls.contains("dirty"), "{ls}");
    s.run(&["prune", "dirty"]).failure();
}

/// A dry run answers with the same facts a real prune acts on: the same
/// decision, in the same words.
#[test]
fn prune_dry_run_and_a_real_prune_agree() {
    let s = Setup::new();
    s.run(&["new", "ready"]).success();
    s.run(&["new", "busy-work"]).success();
    let path = s.path("busy-work");
    std::fs::write(path.join("src/lib.rs"), "pub fn b() {}\n").unwrap();

    s.run(&["prune", "ready", "--dry-run"])
        .success()
        .stdout(predicate::str::contains("would prune"));
    s.run(&["prune", "ready"]).success();

    let dry = s.run(&["prune", "busy-work", "--dry-run"]).failure();
    let dry = String::from_utf8_lossy(&dry.get_output().stdout).into_owned();
    let real = s.run(&["prune", "busy-work"]).failure();
    let real = String::from_utf8_lossy(&real.get_output().stderr).into_owned();
    let reason = "uncommitted changes: src/lib.rs";
    assert!(dry.contains(reason), "{dry}");
    assert!(real.contains(reason), "{real}");
    // The refusal the dry run predicted is the one the real prune gave, in
    // the same words, so a script can read either.
    assert!(dry.contains("has work that pruning would lose"), "{dry}");
    assert!(real.contains("has work that pruning would lose"), "{real}");
    assert!(path.join("src/lib.rs").exists());
}

/// The exit code says whether every named graft would go, the reasons come
/// either way, and `--json` carries the same facts for an agent.
#[test]
fn prune_dry_run_exit_codes_and_json_are_scriptable() {
    let s = Setup::new();
    s.run(&["new", "ok"]).success();
    s.run(&["new", "held-work"]).success();
    let path = s.path("held-work");
    std::fs::write(path.join("README.md"), "edited\n").unwrap();

    s.run(&["prune", "ok", "--dry-run"]).success();
    let json = s.stdout(&["prune", "ok", "--dry-run", "--json"]);
    assert!(json.contains("\"dry_run\":true"), "{json}");

    let refused = s.run(&["prune", "ok", "held-work", "--dry-run", "--json"]);
    let out = refused.failure().get_output().stdout.clone();
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["dry_run"], true);
    assert_eq!(json["would_prune"], 1, "{json}");
    assert_eq!(json["refused"], 1, "{json}");
    let grafts = json["grafts"].as_array().unwrap();
    let held = grafts
        .iter()
        .find(|g| g["name"] == "held-work")
        .unwrap_or_else(|| panic!("{json}"));
    assert_eq!(held["decision"], "refuse");
    assert_eq!(held["code"], "work_would_be_lost");
    assert_eq!(held["discarded_files"], serde_json::json!(["README.md"]));
    assert!(
        held["reason"].as_str().unwrap().contains("--discard"),
        "{json}"
    );

    // A name no Root has is a refusal too, with its own code: one report,
    // one exit status, for a script.
    let out = s
        .run(&["prune", "ok", "ghost", "--dry-run", "--json"])
        .failure()
        .get_output()
        .stdout
        .clone();
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(json["refused"], 1, "{json}");
    assert_eq!(json["would_prune"], 1, "{json}");
}

/// Freed and shared come from the same accounting `graft doctor` reports,
/// side by side, so nobody deletes 26 GB expecting 26 GB back.
#[test]
fn prune_dry_run_reports_freed_beside_shared_as_doctor_counts_it() {
    let s = Setup::new();
    s.run(&["new", "sized"]).success();
    let out = s.stdout(&["prune", "sized", "--dry-run", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let graft = &json["grafts"][0];
    let freed = graft["freed_bytes"].as_u64().unwrap();
    let shared = graft["shared_bytes"].as_u64().unwrap();
    let on_disk = graft["on_disk_bytes"].as_u64().unwrap();
    assert_eq!(freed + shared, on_disk, "{json}");
    assert_eq!(json["freed_bytes"], freed, "{json}");
    assert_eq!(json["shared_bytes"], shared, "{json}");

    let doctor = s.stdout(&["doctor", "--json"]);
    let doctor: serde_json::Value = serde_json::from_str(&doctor).unwrap();
    let space = &doctor["space"][0]["grafts"][0];
    assert_eq!(space["name"], "sized");
    assert_eq!(
        space["freed_by_prune_bytes"].as_u64().unwrap(),
        freed,
        "the dry run and doctor must count the same freed bytes: {doctor}"
    );
    assert_eq!(space["shared_bytes"].as_u64().unwrap(), shared, "{doctor}");
}

/// A landed graft's stale tree is the case a person decides on: the dry run
/// names the files it did not land, and the size next to them.
#[test]
fn prune_dry_run_of_a_landed_graft_names_what_it_did_not_land() {
    let s = Setup::new();
    // The landing commits in Root with git, which needs an identity.
    git(s.repo.path(), &["config", "user.name", "Graft Test"]);
    git(
        s.repo.path(),
        &["config", "user.email", "test@graft.invalid"],
    );
    git(s.repo.path(), &["branch", "land"]);
    s.run(&["new", "landed", "--from", "land"]).success();
    let path = s.path("landed");
    std::fs::write(path.join("README.md"), "landed\n").unwrap();
    git(&path, &["commit", "-q", "-am", "land"]);
    s.run(&["integrate", "landed", "--onto", "land"]).success();
    std::fs::write(path.join("README.md"), "after landing\n").unwrap();

    s.run(&["prune", "landed", "--dry-run"])
        .failure()
        .stdout(predicate::str::contains("would refuse"))
        .stdout(predicate::str::contains("landed"))
        .stdout(predicate::str::contains("would lose"))
        .stdout(predicate::str::contains(
            "uncommitted changes it did not land: README.md",
        ))
        .stdout(predicate::str::contains("frees "));
    assert!(path.join("README.md").exists());
}

/// Several names: the ones that may go, go; the ones that must not are
/// reported and stay. The exit code says it was not all of them.
#[test]
fn prune_several_names_removes_what_it_can_and_reports_the_rest() {
    let s = Setup::new();
    s.run(&["new", "go"]).success();
    s.run(&["new", "keep"]).success();
    let go = s.path("go");
    let keep = s.path("keep");
    std::fs::write(keep.join("README.md"), "edited\n").unwrap();

    s.run(&["prune", "go", "keep"])
        .failure()
        .stdout(predicate::str::contains("Pruned graft go"))
        .stderr(predicate::str::contains(
            "graft keep has work that pruning would lose",
        ));
    assert!(!go.exists(), "the graft that could go went");
    assert!(
        keep.join("README.md").exists(),
        "the refused one is untouched"
    );
    let ls = s.stdout(&["ls"]);
    assert!(!ls.contains("go ") && ls.contains("keep"), "{ls}");
}

/// `--all` is the sweep a laptop with fourteen Roots needs: every graft of
/// this Root, with its decision and its size.
#[test]
fn prune_all_dry_run_names_every_graft() {
    let s = Setup::new();
    for name in ["one", "two", "three"] {
        s.run(&["new", name]).success();
    }
    let path = s.path("two");
    std::fs::write(path.join("README.md"), "edited\n").unwrap();

    let out = s.run(&["prune", "--all", "--dry-run"]).failure();
    let out = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    for name in ["one", "two", "three"] {
        assert!(out.contains(name), "{name} missing from {out}");
    }
    assert!(out.contains("Would prune 2 of 3 grafts"), "{out}");

    // And the real sweep removes the two that may go.
    s.run(&["prune", "--all"])
        .failure()
        .stdout(predicate::str::contains("Pruned graft one"))
        .stderr(predicate::str::contains("graft two has work"));
    let ls = s.stdout(&["ls"]);
    assert!(ls.contains("two") && !ls.contains("one "), "{ls}");
}

#[test]
fn diff_and_status_report_changes_against_the_base() {
    let s = Setup::new();
    s.run(&["new", "d"]).success();
    let path = s.path("d");
    std::fs::write(path.join("README.md"), "hello\nworld\n").unwrap();
    std::fs::remove_file(path.join("src/lib.rs")).unwrap();
    std::fs::write(path.join("new.txt"), "new\n").unwrap();

    let status = s.stdout(&["status", "d"]);
    assert!(
        status.ends_with("  M README.md\n  A new.txt\n  D src/lib.rs\n"),
        "{status}"
    );
    let diff = s.stdout(&["diff", "d"]);
    assert!(diff.contains("+world\n"), "{diff}");
    assert!(
        diff.contains("deleted file mode 100644\n--- a/src/lib.rs\n+++ /dev/null\n"),
        "{diff}"
    );
    assert!(
        diff.contains("new file mode 100644\n--- /dev/null\n+++ b/new.txt\n"),
        "{diff}"
    );
    let ls = s.stdout(&["ls"]);
    assert!(ls.lines().nth(1).unwrap().contains(" 3 "), "{ls}");
}

/// A graft nobody has committed in says so, instead of reporting a zero that
/// reads like a failure (field report: "committed since base: 0; uncommitted:
/// 128" on a fresh graft).
#[test]
fn a_fresh_graft_says_nothing_is_committed_yet() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    std::fs::write(a.join("README.md"), "hello\nworld\n").unwrap();
    std::fs::write(a.join("new.txt"), "new\n").unwrap();

    let text = s.stdout(&["status", "a"]);
    assert!(
        text.contains("  nothing committed yet; 2 files changed vs base\n"),
        "{text}"
    );
    assert!(!text.contains("committed since base:"), "{text}");
    assert!(!text.contains("ahead of base"), "{text}");

    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "work"]);
    let text = s.stdout(&["status", "a"]);
    assert!(
        text.contains("  HEAD is 1 commit ahead of base\n"),
        "{text}"
    );
    assert!(
        text.contains("  2 files committed since base; nothing uncommitted\n"),
        "{text}"
    );

    std::fs::write(a.join("new.txt"), "more\n").unwrap();
    let text = s.stdout(&["status", "a"]);
    assert!(
        text.contains("  2 files committed since base; 1 file uncommitted\n"),
        "{text}"
    );

    s.run(&["new", "b"]).success();
    let clean = s.stdout(&["status", "b"]);
    assert!(
        clean.contains("  nothing committed yet; working tree clean\n"),
        "{clean}"
    );
}

#[test]
fn diff_stat_summarises_a_graft() {
    let s = Setup::new();
    s.run(&["new", "d"]).success();
    let path = s.path("d");
    std::fs::write(path.join("README.md"), "hello\nworld\n").unwrap();
    std::fs::remove_file(path.join("src/lib.rs")).unwrap();
    std::fs::write(path.join("new.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(path.join("blob.bin"), b"\0\x01").unwrap();

    assert_eq!(
        s.stdout(&["diff", "d", "--stat"]),
        concat!(
            " README.md  |   1 +\n",
            " blob.bin   | Bin\n",
            " new.txt    |   3 +++\n",
            " src/lib.rs |   1 -\n",
            " 4 files changed, 4 insertions(+), 1 deletion(-)\n",
        )
    );
    s.run(&["new", "clean"]).success();
    assert_eq!(s.stdout(&["diff", "clean", "--stat"]), "");
}

#[test]
fn bare_diff_uses_the_graft_it_runs_in() {
    let s = Setup::new();
    s.run(&["new", "d"]).success();
    let path = s.path("d");
    std::fs::write(path.join("README.md"), "hello\nworld\n").unwrap();
    for dir in [path.clone(), path.join("src")] {
        let mut cmd = graft(s.home.path());
        cmd.arg("diff").current_dir(&dir);
        let out = String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap();
        assert!(out.starts_with("diff --git a/README.md"), "{out}");
        assert!(out.contains("+world\n"), "{out}");
    }
    graft(s.home.path())
        .args(["diff", "--stat"])
        .current_dir(&path)
        .assert()
        .success()
        .stdout(" README.md | 1 +\n 1 file changed, 1 insertion(+)\n");
}

#[test]
fn bare_diff_in_root_summarises_every_live_graft() {
    let s = Setup::new();
    assert_eq!(s.stdout(&["diff"]), "No live grafts.\n");
    s.run(&["new", "a"]).success();
    s.run(&["new", "b"]).success();
    std::fs::write(s.path("a").join("README.md"), "hello\nworld\n").unwrap();
    let out = s.run(&["diff"]).success();
    let output = out.get_output();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "graft a\n README.md | 1 +\n 1 file changed, 1 insertion(+)\n\ngraft b\n no changes\n"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    for name in ["a", "b"] {
        assert!(
            stderr.contains(&format!("graft: diff of {name} against recorded base ")),
            "{stderr}"
        );
    }
}

#[test]
fn published_ancestry_advances_display_base_without_hiding_local_work() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(s.repo.path().join("upstream.txt"), "published\n").unwrap();
    // Only the file this test means: `graft init` left a graft.toml in
    // Root, and committing that too is not what "upstream moved" tests.
    git(s.repo.path(), &["add", "upstream.txt"]);
    git(s.repo.path(), &["commit", "-qm", "upstream"]);
    let published = git_out(s.repo.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(&a, &["checkout", "-B", "main"]);
    git(&a, &["pull", "--ff-only", "root", "main"]);
    let listing: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    assert_eq!(listing["grafts"][0]["base"], published);
    assert_eq!(listing["grafts"][0]["recorded_base"], base);
    assert_eq!(listing["grafts"][0]["changed"], 0);
    let text = s.stdout(&["status", "a"]);
    assert!(
        text.contains(&format!(
            "base {} (recorded {}",
            &published[..7],
            &base[..7]
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "  nothing changed since base {}; `graft diff a` still shows 1 path changed since recorded base {}\n",
            &published[..7],
            &base[..7]
        )),
        "{text}"
    );
    assert!(!text.contains("committed since base:"), "{text}");
    let ls = s.stdout(&["ls", "--no-disk"]);
    assert!(ls.lines().nth(1).unwrap().contains(&published[..7]), "{ls}");

    std::fs::write(a.join("local.txt"), "private\n").unwrap();
    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "local"]);
    let head = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    let view = &status["grafts"][0];
    assert_eq!(view["base"], published);
    assert_eq!(view["recorded_base"], base);
    assert_eq!(view["committed"], 1);
    assert_eq!(view["uncommitted"], 0);
    assert_eq!(
        view["changes"],
        serde_json::json!([{"kind": "A", "path": "local.txt"}])
    );
    assert!(
        s.stdout(&["status", "a"])
            .contains("  1 file committed since base; nothing uncommitted\n")
    );
    let listing: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    assert_eq!(listing["grafts"][0]["changed"], 1);
    let ring = s.stdout(&["ring", "a", "clean"]);
    assert!(
        ring.contains(&format!(
            "snapshot of HEAD {} + 0 uncommitted paths vs HEAD",
            &head[..7]
        )),
        "{ring}"
    );
    let rings: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ring", "a", "--list", "--json"])).unwrap();
    assert_eq!(rings[0]["head"], head);
    assert_eq!(rings[0]["uncommitted_paths"], 0);
    assert_eq!(rings[0]["entries"], 0);
    assert_ne!(rings[0]["commit"], head);
    std::fs::write(a.join("loose.txt"), "untracked\n").unwrap();
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["uncommitted"], 1);
    let ring: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ring", "a", "dirty", "--json"])).unwrap();
    assert_eq!(ring["uncommitted_paths"], 1);
    assert_eq!(ring["head"], head);
    std::fs::write(
        s.repo.path().join("later-upstream.txt"),
        "published later\n",
    )
    .unwrap();
    git(s.repo.path(), &["add", "-A"]);
    git(s.repo.path(), &["commit", "-qm", "upstream again"]);
    let merged_base = git_out(s.repo.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(&a, &["fetch", "root"]);
    git(&a, &["merge", "--no-edit", "root/main"]);
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["base"], merged_base);
    assert_eq!(status["grafts"][0]["committed"], 1);
    assert_eq!(status["grafts"][0]["uncommitted"], 1);
    assert_eq!(s.store().grafts().unwrap()[0].base_commit.as_str(), base);
}

#[test]
fn display_base_uses_remote_refs_and_keeps_recorded_base_after_reset() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(a.join("remote.txt"), "published elsewhere\n").unwrap();
    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "remote"]);
    let published = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&a, &["update-ref", "refs/remotes/origin/main", &published]);
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["base"], published);
    assert_eq!(status["grafts"][0]["changes"], serde_json::json!([]));
    git(&a, &["checkout", "--orphan", "unrelated"]);
    git(&a, &["commit", "-qm", "unrelated"]);
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["base"], base);
}

#[test]
fn pushed_commits_stay_visible_in_status_and_diff_names_its_base() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(a.join("docs.md"), "docs\n").unwrap();
    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "docs"]);
    std::fs::write(a.join("README.md"), "more\n").unwrap();
    git(&a, &["commit", "-qam", "more"]);
    let head = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();

    let text = s.stdout(&["status", "a"]);
    assert!(
        text.contains("  HEAD is 2 commits ahead of base\n"),
        "{text}"
    );
    s.run(&["diff", "a"])
        .success()
        .stderr(predicate::str::contains(format!(
            "graft: diff of a against recorded base {}, the base `graft integrate` uses\n",
            &base[..7]
        )));

    git(
        &a,
        &["update-ref", "refs/remotes/origin/docs-parity", &head],
    );
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    let view = &status["grafts"][0];
    assert_eq!(view["base"], head);
    assert_eq!(view["recorded_base"], base);
    assert_eq!(view["published_on"], "origin/docs-parity");
    assert_eq!(view["committed"], 0);
    assert_eq!(view["ahead"], 0);
    assert_eq!(view["ahead_of_recorded"], 2);
    assert_eq!(view["committed_since_recorded"], 2);
    assert_eq!(view["changes"], serde_json::json!([]));

    let text = s.stdout(&["status", "a"]);
    for line in [
        format!(
            "base {} (recorded {})\n",
            &head[..7],
            &base[..7]
        ),
        format!(
            "  base {}: newest commit of HEAD published on origin/docs-parity; status and ls count changes from it\n",
            &head[..7]
        ),
        format!(
            "  recorded base {}: where the graft started; diff, integrate and materialize compare against it\n",
            &base[..7]
        ),
        "  HEAD is 0 commits ahead of base, 2 commits ahead of recorded base (2 paths committed since it)\n".to_owned(),
        format!(
            "  nothing changed since base {}; `graft diff a` still shows 2 paths changed since recorded base {}\n",
            &head[..7],
            &base[..7]
        ),
    ] {
        assert!(text.contains(&line), "{line:?} not in {text}");
    }
    assert!(!text.contains("advanced by pull"), "{text}");

    let diff = s.run(&["diff", "a"]).success().stderr(predicate::str::contains(format!(
        "graft: diff of a against recorded base {}, the base `graft integrate` uses; `graft status` counts from base {} (published on origin/docs-parity)\n",
        &base[..7],
        &head[..7]
    )));
    let diff = String::from_utf8(diff.get_output().stdout.clone()).unwrap();
    assert!(diff.contains("+++ b/docs.md\n"), "{diff}");
    assert!(diff.contains("+++ b/README.md\n"), "{diff}");
}

#[test]
fn dangling_remote_head_does_not_break_listing_or_status() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    git(
        &a,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/pruned",
        ],
    );
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["base"], base);
    assert_eq!(status["grafts"][0]["changes"], serde_json::json!([]));
    let ls: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    assert_eq!(ls["grafts"][0]["changed"], 0);
}

#[test]
fn unborn_head_keeps_recorded_base_and_lists_uncommitted_paths() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let base = git_out(&a, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&a, &["checkout", "--orphan", "unborn"]);
    let status: serde_json::Value =
        serde_json::from_str(&s.stdout(&["status", "a", "--json"])).unwrap();
    assert_eq!(status["grafts"][0]["base"], base);
    assert_eq!(status["grafts"][0]["recorded_base"], base);
    assert_eq!(status["grafts"][0]["committed"], 0);
    assert_eq!(status["grafts"][0]["uncommitted"], 2);
    let ls: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    assert_eq!(ls["grafts"][0]["base"], base);
    assert_eq!(ls["grafts"][0]["changed"], 0);
}

#[test]
fn display_base_errors_warn_and_fall_back_to_recorded_base() {
    let s = Setup::new();
    s.run(&["new", "a"]).success();
    let base = git_out(&s.path("a"), &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    std::fs::write(
        s.repo.path().join(".git/refs/heads/broken"),
        "not an object id\n",
    )
    .unwrap();
    for args in [
        vec!["ls", "--json", "--no-disk"],
        vec!["status", "a", "--json"],
    ] {
        let result = s
            .run(&args)
            .success()
            .stderr(predicate::str::contains("using recorded base"));
        let v: serde_json::Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
        assert_eq!(v["grafts"][0]["base"], base);
    }
}

#[test]
fn diff_applies_to_the_base_checkout() {
    let s = Setup::new();
    for (name, contents) in [
        ("empty-deleted", ""),
        ("deleted.sh", "#!/bin/sh\necho old\n"),
    ] {
        std::fs::write(s.repo.path().join(name), contents).unwrap();
    }
    std::fs::set_permissions(
        s.repo.path().join("deleted.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::os::unix::fs::symlink("README.md", s.repo.path().join("old-link")).unwrap();
    git(s.repo.path(), &["add", "-A"]);
    git(s.repo.path(), &["commit", "-qm", "diff base"]);
    s.run(&["new", "patch"]).success();
    let path = s.path("patch");
    assert_eq!(s.stdout(&["diff", "patch"]), "");
    for name in ["src/lib.rs", "empty-deleted", "deleted.sh", "old-link"] {
        std::fs::remove_file(path.join(name)).unwrap();
    }
    for (name, contents) in [
        ("README.md", "hello\nworld\n"),
        ("AUTH.md", "new\n"),
        ("empty-added", ""),
        ("no-newline", "new"),
        ("added.sh", "#!/bin/sh\necho new\n"),
    ] {
        std::fs::write(path.join(name), contents).unwrap();
    }
    std::fs::set_permissions(
        path.join("added.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::os::unix::fs::symlink("AUTH.md", path.join("new-link")).unwrap();
    let diff = s.stdout(&["diff", "patch"]);
    for header in [
        "new file mode 100644\n",
        "new file mode 100755\n",
        "new file mode 120000\n",
        "deleted file mode 100755\n",
        "deleted file mode 120000\n",
        "@@ -0,0 +1,1 @@\n+new\n",
        "@@ -1,1 +0,0 @@\n-pub fn a() {}\n",
    ] {
        assert!(diff.contains(header), "missing {header:?}: {diff}");
    }
    let output_file = s.home.path().join("diff.patch");
    std::fs::write(&output_file, diff).unwrap();
    git_out(
        s.repo.path(),
        &["apply", "--check", output_file.to_str().unwrap()],
    );
    git_out(s.repo.path(), &["apply", output_file.to_str().unwrap()]);
    for name in [
        "README.md",
        "AUTH.md",
        "empty-added",
        "no-newline",
        "added.sh",
    ] {
        assert_eq!(
            std::fs::read(s.repo.path().join(name)).unwrap(),
            std::fs::read(path.join(name)).unwrap(),
            "{name}"
        );
    }
    for name in ["src/lib.rs", "empty-deleted", "deleted.sh", "old-link"] {
        assert!(std::fs::symlink_metadata(s.repo.path().join(name)).is_err());
    }
    assert_eq!(
        std::fs::metadata(s.repo.path().join("added.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(
        std::fs::read_link(s.repo.path().join("new-link")).unwrap(),
        Path::new("AUTH.md")
    );
}

#[test]
fn commands_work_from_inside_a_graft() {
    let s = Setup::new();
    s.run(&["new", "inner"]).success();
    let path = s.path("inner");
    std::fs::write(path.join("README.md"), "x\n").unwrap();
    let status = String::from_utf8(
        graft(s.home.path())
            .arg("status")
            .current_dir(path.join("src"))
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )
    .unwrap();
    assert!(status.starts_with("graft inner (live)"), "{status}");
    assert!(status.contains("  M README.md"), "{status}");
    // A sibling created from inside a graft branches from Root's HEAD.
    graft(s.home.path())
        .args(["new", "sibling"])
        .current_dir(&path)
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(s.path("sibling").join("README.md")).unwrap(),
        "hello\n"
    );
}

/// AGENTS.md Phase 2: the copy fallback works and prints a single clear
/// warning. On a reflink filesystem there must be no warning at all.
#[test]
fn warns_exactly_once_when_copying_instead_of_reflinking() {
    let s = Setup::new();
    let reflinks = graft_fs::probe_reflink(s.repo.path()).unwrap();
    let out = s.run(&["new", "w"]).success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    let warnings: Vec<_> = stderr
        .lines()
        .filter(|l| l.starts_with("graft: warning:"))
        .collect();
    if reflinks {
        assert!(warnings.is_empty(), "{stderr}");
    } else {
        assert_eq!(warnings.len(), 1, "{stderr}");
        assert!(
            warnings[0].contains("does not support reflinks"),
            "{stderr}"
        );
        assert!(warnings[0].contains("full size on disk"), "{stderr}");
        assert_eq!(
            std::fs::read_to_string(s.path("w").join("src/lib.rs")).unwrap(),
            "pub fn a() {}\n"
        );
    }
}

fn copy_warnings(out: &assert_cmd::assert::Assert) -> Vec<String> {
    String::from_utf8(out.get_output().stderr.clone())
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("graft: warning:") && l.contains("instead of reflink"))
        .map(str::to_owned)
        .collect()
}

/// Planx field report: on a filesystem without reflinks the copy warning
/// is shown once per Root, then only the counts line says files were
/// copied; `[fs] copy_warning` restores or silences it.
#[test]
fn copy_warning_is_shown_once_per_root_unless_configured() {
    let s = Setup::new();
    if graft_fs::probe_reflink(s.repo.path()).unwrap() {
        return;
    }
    let first = copy_warnings(&s.run(&["new", "w1"]).success());
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].contains("[fs] copy_warning"), "{first:?}");
    // The cost is told as the copy starts: file count and size.
    assert!(
        first[0].starts_with("graft: warning: copying 2 files (")
            && first[0].contains(" B) instead of reflinking them"),
        "{first:?}"
    );
    let second = s.run(&["new", "w2"]).success();
    assert_eq!(copy_warnings(&second), Vec::<String>::new());
    let stdout = String::from_utf8(second.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("0 files reflinked"), "{stdout}");
    let json: serde_json::Value = serde_json::from_slice(
        &s.run(&["new", "w2j", "--json"])
            .success()
            .get_output()
            .stdout,
    )
    .unwrap();
    assert_eq!(json["reflinked"], 0, "{json}");
    assert!(json["copied"].as_u64().unwrap() > 0, "{json}");
    // The copy is a figure of its own, before it is a count of what happened.
    let copy = &json["copy"];
    assert!(
        copy["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("does not support reflinks"),
        "{json}"
    );
    assert_eq!(
        copy["files"].as_u64(),
        json["tree"]["files"].as_u64(),
        "{json}"
    );
    assert!(copy["bytes"].as_u64().unwrap() > 0, "{json}");

    let config = s.home.path().join("config.toml");
    std::fs::write(&config, "[fs]\ncopy_warning = \"always\"\n").unwrap();
    for name in ["w3", "w4"] {
        let warned = copy_warnings(&s.run(&["new", name]).success());
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(!warned[0].contains("[fs] copy_warning"), "{warned:?}");
    }
    std::fs::write(&config, "[fs]\ncopy_warning = \"never\"\n").unwrap();
    let home = GraftHome::from_path(s.home.path()).unwrap();
    let roots = graft_store::registry::list_roots(&home).unwrap();
    let root = home.root_dir(&roots[0].0.id);
    std::fs::remove_file(root.join("copy-fallback")).unwrap();
    assert_eq!(
        copy_warnings(&s.run(&["new", "w5"]).success()),
        Vec::<String>::new()
    );
    let doctor = s.stdout(&["doctor"]);
    assert!(doctor.contains("copy warn"), "{doctor}");
    assert!(doctor.contains("off;"), "{doctor}");
}

/// `$GRAFT_HOME` on another filesystem forces copies: one warning naming
/// the reason. Runs where /dev/shm is a separate filesystem (Linux CI).
#[test]
fn warns_once_when_graft_home_is_on_another_filesystem() {
    let shm = Path::new("/dev/shm");
    let repo = git_repo();
    if !shm.is_dir() || graft_fs::same_filesystem(shm, repo.path()).unwrap_or(true) {
        return;
    }
    let home = tempfile::tempdir_in(shm).unwrap();
    let run = |args: &[&str]| {
        graft(home.path())
            .args(args)
            .current_dir(repo.path())
            .assert()
    };
    run(&["init"]).success();
    let out = run(&["new", "far"]).success();
    let stderr = String::from_utf8(out.get_output().stderr.clone()).unwrap();
    let warnings: Vec<_> = stderr
        .lines()
        .filter(|l| l.starts_with("graft: warning:"))
        .collect();
    assert_eq!(warnings.len(), 1, "{stderr}");
    assert!(warnings[0].contains("different filesystems"), "{stderr}");
}

#[test]
fn concurrent_new_with_one_name_creates_one_graft() {
    let s = Setup::new();
    let children: Vec<_> = (0..8)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_graft"))
                .args(["new", "race"])
                .current_dir(s.repo.path())
                .env("GRAFT_HOME", s.home.path())
                .env_remove("GRAFT_LOG")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let ok = children
        .into_iter()
        .map(|c| c.wait_with_output().unwrap())
        .filter(|o| o.status.success())
        .count();
    assert_eq!(ok, 1);
    assert_eq!(s.store().grafts().unwrap().len(), 1);
    let path = s.path("race");
    assert_eq!(git_out(&path, &["status", "--porcelain"]), "");
    let mounts: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
    assert_eq!(
        mounts.len(),
        1,
        "losers must leave no temporary directories: {mounts:?}"
    );
}

/// Rings and rewind on a reflink graft (ADR 0038): a ring snapshots the
/// working tree (tracked and untracked files, not ignored ones) and HEAD;
/// rewind restores them, saving the current state as an undo ring first.
#[test]
fn reflink_rings_snapshot_and_rewind_the_working_tree() {
    let s = Setup::new();
    let r = s.repo.path();
    std::fs::write(r.join(".gitignore"), "/target/\n").unwrap();
    git(r, &["add", ".gitignore"]);
    git(r, &["commit", "-qm", "ignore"]);
    s.run(&["new", "a"]).success();
    let a = s.path("a");
    let gita = |args: &[&str]| git_out(&a, args).trim().to_owned();
    let base = gita(&["rev-parse", "HEAD"]);

    std::fs::write(a.join("src/lib.rs"), "pub fn v1() {}\n").unwrap();
    std::fs::write(a.join("notes.txt"), "untracked\n").unwrap();
    s.run(&["ring", "a", "first"])
        .success()
        .stdout(predicate::str::contains("Ringed graft a as first"));

    // Later work: an edit, a new file, a commit, and build output.
    std::fs::write(a.join("src/lib.rs"), "pub fn v2() {}\n").unwrap();
    std::fs::remove_file(a.join("notes.txt")).unwrap();
    std::fs::write(a.join("later.txt"), "later\n").unwrap();
    git(&a, &["add", "-A"]);
    git(&a, &["commit", "-qm", "later work"]);
    let later = gita(&["rev-parse", "HEAD"]);
    std::fs::create_dir_all(a.join("target")).unwrap();
    std::fs::write(a.join("target/build.o"), "obj").unwrap();

    let out = s.stdout(&["rewind", "a", "first"]);
    assert!(out.contains("To undo: graft rewind a undo-2"), "{out}");
    assert_eq!(
        std::fs::read_to_string(a.join("src/lib.rs")).unwrap(),
        "pub fn v1() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("notes.txt")).unwrap(),
        "untracked\n"
    );
    assert!(
        !a.join("later.txt").exists(),
        "a file the ring did not have stayed"
    );
    assert_eq!(gita(&["rev-parse", "HEAD"]), base, "HEAD did not go back");
    assert!(
        a.join("target/build.o").is_file(),
        "an ignored file was touched"
    );
    // Back where it was: the rewind undoes cleanly.
    s.run(&["rewind", "a", "undo-2"]).success();
    assert_eq!(
        std::fs::read_to_string(a.join("src/lib.rs")).unwrap(),
        "pub fn v2() {}\n"
    );
    assert!(a.join("later.txt").is_file() && !a.join("notes.txt").exists());
    assert_eq!(gita(&["rev-parse", "HEAD"]), later);

    let v: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ring", "a", "--list", "--json"])).unwrap();
    let labels: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"first") && labels.contains(&"undo-2"),
        "{v}"
    );
    s.run(&["ring", "a", "first"])
        .failure()
        .stderr(predicate::str::contains("exists already"));
    s.run(&["rewind", "a", "nope"])
        .failure()
        .stderr(predicate::str::contains("no ring named nope"));
    // Rings belong to the graft and go with it.
    s.run(&["prune", "a", "--force"]).success();
    assert_eq!(git_out(r, &["for-each-ref", "refs/worktree"]).trim(), "");
}

/// A directory outside every repository, for commands a helper script runs
/// from: no Root contains it, and nothing is registered below it.
fn elsewhere() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// `graft` in `home`, run from somewhere other than its repository.
fn away(home: &Path, dir: &Path, args: &[&str]) -> assert_cmd::Command {
    let mut c = graft(home);
    c.args(args).current_dir(dir);
    c
}

#[test]
fn path_status_diff_and_prune_work_outside_every_repository() {
    let s = Setup::new();
    s.run(&["new", "auth"]).success();
    let wanted = s.path("auth");
    let far = elsewhere();

    assert_eq!(
        String::from_utf8(
            away(s.home.path(), far.path(), &["path", "auth"])
                .assert()
                .success()
                .get_output()
                .stdout
                .clone()
        )
        .unwrap(),
        format!("{}\n", wanted.display())
    );
    away(s.home.path(), far.path(), &["status", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::contains("graft auth (live)"));
    away(s.home.path(), far.path(), &["diff", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());

    // A subdirectory of the graft names the same graft.
    std::fs::create_dir_all(wanted.join("src")).unwrap();
    away(s.home.path(), &wanted.join("src"), &["path", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with(wanted.display().to_string()));

    // Prune from there too: it finds the graft, and leaves nothing behind.
    away(s.home.path(), far.path(), &["prune", "auth", "--wait"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Pruned graft auth"));
    assert!(!wanted.exists());
}

#[test]
fn a_name_one_other_root_has_is_found_from_inside_a_repository() {
    let s = Setup::new();
    s.run(&["new", "auth"]).success();
    let wanted = s.path("auth");
    let other = git_repo();
    graft(s.home.path())
        .args(["init", "--json"])
        .current_dir(other.path())
        .assert()
        .success();

    away(s.home.path(), other.path(), &["path", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with(wanted.display().to_string()));
    // A repository nobody registered is searched too: the graft is in the
    // registry, and the name is what was asked for.
    let stranger = git_repo();
    away(s.home.path(), stranger.path(), &["path", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with(wanted.display().to_string()));
    away(s.home.path(), stranger.path(), &["path", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named nope"));
}

#[test]
fn a_name_two_roots_share_is_refused_until_root_picks_one() {
    let s = Setup::new();
    s.run(&["new", "auth"]).success();
    let first = s.path("auth");
    let other = git_repo();
    graft(s.home.path())
        .arg("init")
        .current_dir(other.path())
        .assert()
        .success();
    graft(s.home.path())
        .args(["new", "auth"])
        .current_dir(other.path())
        .assert()
        .success();
    let second = PathBuf::from(
        String::from_utf8(
            away(s.home.path(), other.path(), &["path", "auth"])
                .assert()
                .success()
                .get_output()
                .stdout
                .clone(),
        )
        .unwrap()
        .trim(),
    );
    assert_ne!(first, second);

    let far = elsewhere();
    for args in [
        &["path", "auth"][..],
        &["status", "auth"][..],
        &["diff", "auth"][..],
        &["prune", "auth"][..],
    ] {
        away(s.home.path(), far.path(), args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("exists in 2 Roots"))
            .stderr(predicate::str::contains(
                s.repo.path().display().to_string(),
            ))
            .stderr(predicate::str::contains(other.path().display().to_string()))
            .stderr(predicate::str::contains("--root"));
    }
    // `--root` picks one, and each graft survives as its own.
    for (root, path) in [(s.repo.path(), &first), (other.path(), &second)] {
        let out = away(
            s.home.path(),
            far.path(),
            &["--root", &root.display().to_string(), "path", "auth"],
        )
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
        assert_eq!(
            String::from_utf8(out).unwrap().trim(),
            path.display().to_string()
        );
    }
    // Running inside one of the Roots is unambiguous without --root.
    away(s.home.path(), s.repo.path(), &["path", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::contains(first.display().to_string()));
}

#[test]
fn an_unknown_name_keeps_the_error_the_directory_gives() {
    let far = elsewhere();
    let home = tempfile::tempdir().unwrap();
    away(home.path(), far.path(), &["path", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::starts_with("graft: not a git repository: "));

    let s = Setup::new();
    away(s.home.path(), s.repo.path(), &["path", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named nope"));
    // With a registry to search, a name no Root has is the whole answer,
    // even from outside every repository.
    away(s.home.path(), far.path(), &["path", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named nope"));
}

/// A directory a `.gitignore` in its own subdirectory ignores is cloned the
/// same way a top-level `node_modules` is (the Swift package manager's
/// `.build` next to its package, as the field report asked).
#[test]
fn clone_ignored_takes_a_directory_a_nested_gitignore_ignores() {
    let s = Setup::new();
    let r = s.repo.path();
    std::fs::create_dir_all(r.join("apps/app-mac")).unwrap();
    std::fs::write(r.join("apps/app-mac/.gitignore"), ".build\n").unwrap();
    git(r, &["add", "apps/app-mac/.gitignore"]);
    git(r, &["commit", "-qm", "swiftpm ignores"]);
    std::fs::create_dir_all(r.join("apps/app-mac/.build/debug")).unwrap();
    std::fs::write(r.join("apps/app-mac/.build/debug/App"), "binary").unwrap();

    let out = s.stdout(&[
        "new",
        "mac",
        "--clone-ignored",
        "apps/app-mac/.build",
        "--json",
    ]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["cloned"][0]["path"], "apps/app-mac/.build", "{v}");
    let mac = s.path("mac");
    assert_eq!(
        std::fs::read_to_string(mac.join("apps/app-mac/.build/debug/App")).unwrap(),
        "binary"
    );
    // A subdirectory of an ignored directory is ignored too, and a path a
    // nested .gitignore does not cover is still refused.
    for (arg, ok) in [("apps/app-mac/.build/debug", true), ("apps/app-mac", false)] {
        let mut cmd = s.cmd(&["new", "sub", "--clone-ignored", arg]);
        let assert = cmd.assert();
        if ok {
            assert.success();
            s.run(&["prune", "sub", "--force"]).success();
        } else {
            assert
                .failure()
                .stderr(predicate::str::contains("not ignored by git in Root"));
        }
    }
}

#[test]
fn new_says_how_big_the_working_tree_it_made_is() {
    let s = Setup::new();
    // A file of a known size, and a symbolic link, on top of the two files
    // the fixture already has.
    std::fs::write(s.repo.path().join("big.bin"), vec![7u8; 4096]).unwrap();
    std::os::unix::fs::symlink("README.md", s.repo.path().join("link")).unwrap();
    git(s.repo.path(), &["add", "-A"]);
    // init excludes graft.toml, so stage it explicitly to count it.
    git(s.repo.path(), &["add", "-f", "graft.toml"]);
    git(s.repo.path(), &["commit", "-q", "-m", "big"]);

    // Every file the tree holds, and their sizes, walked by the test
    // rather than read off graft's own counters.
    let (mut files, mut bytes) = (0_u64, 0_u64);
    let mut stack = vec![s.repo.path().to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let meta = std::fs::symlink_metadata(entry.path()).unwrap();
            if meta.is_dir() {
                if entry.file_name() != ".git" {
                    stack.push(entry.path());
                }
            } else if meta.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }

    let out = s.stdout(&["new", "a"]);
    let line = out
        .lines()
        .find(|l| l.contains("working tree: "))
        .unwrap_or_default()
        .to_owned();
    assert!(line.contains(&format!("{files} files")), "{out}");
    assert!(
        line.contains("1 symbolic link"),
        "a symlink is named, not counted as a file: {out}"
    );
    let size = line.rsplit(", ").next().unwrap_or_default();
    assert!(
        size.ends_with("KiB") || size.ends_with('B'),
        "the line ends with the size: {line}"
    );

    let json: serde_json::Value = serde_json::from_str(&s.stdout(&["new", "b", "--json"])).unwrap();
    assert_eq!(json["tree"]["files"], files, "{json}");
    assert_eq!(json["tree"]["bytes"], bytes, "{json}");
    assert_eq!(json["tree"]["symlinks"], 1, "{json}");
}

#[test]
fn ls_names_the_branch_a_graft_lands_on_and_when_it_was_last_used() {
    let s = Setup::new();
    s.run(&["new", "auth"]).success();
    let ls = s.stdout(&["ls"]);
    let header = ls.lines().next().unwrap();
    assert!(
        header.contains("BRANCH") && header.contains("LAST USE"),
        "{ls}"
    );
    let row = ls.lines().nth(1).unwrap();
    assert!(row.contains("main"), "the branch it was cut from: {ls}");
    assert!(row.contains("just now"), "created a moment ago: {ls}");

    // A write into the graft is what "last used" tracks: the column shows
    // the age of the newest file, not of the record.
    let dir = s.path("auth");
    std::fs::write(dir.join("README.md"), "changed\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(&s.stdout(&["ls", "--json"])).unwrap();
    let g = &json["grafts"][0];
    assert_eq!(g["landing_branch"], "main");
    assert_eq!(g["landing_branch_source"], "base_ref");
    assert_eq!(g["last_used_source"], "working tree");
    let at = g["last_used_at"].as_str().unwrap();
    assert!(at.ends_with('Z'), "an RFC 3339 instant: {at}");
    let shown = s.stdout(&["ls"]);
    assert!(
        shown.lines().nth(1).unwrap().contains("just now"),
        "{shown}"
    );
}

#[test]
fn ls_leaves_the_branch_column_out_when_no_graft_has_a_branch() {
    let s = Setup::new();
    let sha = git_out(s.repo.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    s.run(&["new", "pinned", "--from", &sha]).success();
    let ls = s.stdout(&["ls"]);
    let header = ls.lines().next().unwrap();
    assert!(!header.contains("BRANCH"), "a commit is not a branch: {ls}");
    assert!(header.contains("LAST USE"), "{ls}");
    let json: serde_json::Value = serde_json::from_str(&s.stdout(&["ls", "--json"])).unwrap();
    let g = &json["grafts"][0];
    assert!(g["landing_branch"].is_null(), "{g}");
    assert!(g["landing_branch_source"].is_null(), "{g}");
}

#[test]
fn ls_names_the_branch_a_landed_graft_landed_on() {
    let s = Setup::new();
    git_out(s.repo.path(), &["branch", "land"]);
    s.run(&["new", "shipped", "--from", "land"]).success();
    let dir = s.path("shipped");
    std::fs::write(dir.join("new-file"), "x\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: x"]);
    s.run(&["integrate", "shipped", "--onto", "land"]).success();
    let json: serde_json::Value = serde_json::from_str(&s.stdout(&["ls", "--json"])).unwrap();
    let g = &json["grafts"][0];
    assert_eq!(g["state"], "integrated");
    assert_eq!(g["landing_branch"], "land");
    assert_eq!(g["landing_branch_source"], "landed");
    let ls = s.stdout(&["ls"]);
    assert!(ls.lines().nth(1).unwrap().contains("land"), "{ls}");
}

#[test]
fn ls_without_disk_says_last_use_came_from_the_record() {
    let s = Setup::new();
    s.run(&["new", "auth"]).success();
    let json: serde_json::Value =
        serde_json::from_str(&s.stdout(&["ls", "--json", "--no-disk"])).unwrap();
    let g = &json["grafts"][0];
    assert!(g["disk_bytes"].is_null(), "{g}");
    assert_eq!(g["last_used_source"], "record", "{g}");
    assert!(g["last_used_at"].as_str().is_some(), "{g}");
}

/// What `graft ls` says a graft saves against a full copy of itself, which
/// on a filesystem without reflinks is honestly nothing.
#[test]
fn ls_says_what_a_graft_saves_against_a_full_copy() {
    let s = Setup::new();
    std::fs::write(s.repo.path().join("big.bin"), vec![7u8; 1 << 20]).unwrap();
    git(s.repo.path(), &["add", "big.bin"]);
    git(s.repo.path(), &["commit", "-q", "-m", "big"]);
    s.run(&["new", "a"]).success();
    s.run(&["new", "b"]).success();

    let ls = s.stdout(&["ls"]);
    let header = ls.lines().next().unwrap();
    assert!(header.contains("SAVES"), "no SAVES column: {ls}");
    let v: serde_json::Value = serde_json::from_str(&s.stdout(&["ls", "--json"])).unwrap();
    for g in v["grafts"].as_array().unwrap() {
        let disk = g["disk_bytes"].as_u64().unwrap();
        let full = g["full_copy_bytes"].as_u64().unwrap();
        let saved = g["saved_bytes"].as_u64().unwrap();
        let percent = g["saved_percent"].as_u64().unwrap();
        assert!(full >= 1 << 20, "{g}");
        assert_eq!(saved + disk, full, "saved and disk add up to a copy: {g}");
        assert!(percent <= 100, "{g}");
        // A copy costs as much as a copy: the honest 0% must be shown.
        if !crate::reflinks_here(s.home.path(), s.repo.path()) {
            assert_eq!(saved, 0, "a copy saves nothing: {g}");
            assert_eq!(percent, 0, "{g}");
            let idx = header
                .split_whitespace()
                .position(|c| c == "SAVES")
                .unwrap();
            let row = ls
                .lines()
                .find(|l| l.starts_with(&format!("{} ", g["name"].as_str().unwrap())))
                .unwrap();
            let cell = row
                .split("  ")
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .nth(idx)
                .unwrap();
            assert_eq!(cell, "0%", "SAVES cell of {row}");
        }
    }
}
