//! Package managers inside a graft: the store a cloned dependency tree
//! names, and whether a run keeps it trusted (ADR 0076).
//!
//! The pnpm cases that need a real pnpm are skipped when it is not
//! installed, as the npm layer tests are; set `GRAFT_E2E_REQUIRE_PNPM=1` to
//! make a missing pnpm a failure.

use std::path::{Path, PathBuf};
use std::process::Command;

use predicates::prelude::*;

use crate::{git, graft};

/// A repository with an ignored `web/node_modules` holding `marker`, as
/// `--clone-ignored` would find it.
struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
    store: tempfile::TempDir,
}

impl Fixture {
    fn new(marker: impl Fn(&Path) -> String) -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let p = repo.path();
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join(".gitignore"), "node_modules/\n").unwrap();
        std::fs::create_dir_all(p.join("web")).unwrap();
        std::fs::write(p.join("web/package.json"), "{\"name\":\"web\"}\n").unwrap();
        let modules = p.join("web/node_modules");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::write(modules.join(".modules.yaml"), marker(store.path())).unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "deps"]);
        let f = Self { home, repo, store };
        f.run(&["init"]).assert().success();
        f
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        // A CI runner sets `CI` itself, and these tests assert exactly what
        // graft adds to the environment: start from a caller that said
        // nothing.
        c.env_remove("CI");
        c
    }

    fn run(&self, args: &[&str]) -> assert_cmd::Command {
        let mut c = self.cmd();
        c.args(args).current_dir(self.repo.path());
        c
    }

    /// Creates the graft and returns its path.
    fn new_graft(&self, name: &str) -> PathBuf {
        self.run(&["new", name, "--clone-ignored", "web/node_modules"])
            .assert()
            .success();
        let dir = self
            .run(&["path", name])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap();
        PathBuf::from(dir)
    }
}

/// A pnpm marker naming `store`, in the form pnpm 10 writes.
fn marker(store: &Path) -> String {
    format!(
        "hoistPattern:\n  - '*'\nlayoutVersion: 5\npackageManager: pnpm@10.18.3\nstoreDir: {}\nvirtualStoreDir: .pnpm\n",
        store.display()
    )
}

#[test]
fn a_run_pins_the_store_the_cloned_marker_names() {
    let f = Fixture::new(marker);
    f.new_graft("a");
    f.run(&[
        "run",
        "a",
        "--",
        "sh",
        "-c",
        "echo \"$npm_config_store_dir\"",
    ])
    .assert()
    .success()
    .stdout(predicate::str::contains(
        f.store.path().display().to_string(),
    ));
}

#[test]
fn a_run_without_dependency_markers_sets_no_store() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(repo.path().join("README.md"), "hi\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "first"]);
    graft(home.path())
        .args(["init"])
        .current_dir(repo.path())
        .assert()
        .success();
    graft(home.path())
        .args(["new", "a"])
        .current_dir(repo.path())
        .assert()
        .success();
    graft(home.path())
        .args([
            "run",
            "a",
            "--",
            "sh",
            "-c",
            "echo \"[$npm_config_store_dir]\"",
        ])
        .current_dir(repo.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("[]"));
}

/// A marker whose store is not on this machine cannot keep the tree
/// trusted: a run with no terminal to ask must let pnpm rebuild it instead
/// of aborting on the purge prompt, and say so.
#[test]
fn a_run_whose_store_is_gone_lets_pnpm_reinstall_instead_of_aborting() {
    let f = Fixture::new(|_: &Path| {
        "layoutVersion: 5\npackageManager: pnpm@10.18.3\nstoreDir: /nonexistent/pnpm/store/v10\n"
            .to_owned()
    });
    f.new_graft("a");
    f.run(&["run", "a", "--", "sh", "-c", "echo \"ci=$CI\""])
        .write_stdin("")
        .assert()
        .success()
        .stdout(predicate::str::contains("ci=1"));
    f.run(&["run", "a", "--", "sh", "-c", "true"])
        .assert()
        .stderr(predicate::str::contains(
            "pnpm re-installs it in this graft",
        ));
}

/// The cloned tree itself is not part of the delta, and neither is a store
/// pnpm would have put beside it.
#[test]
fn a_run_leaves_the_cloned_tree_and_any_store_out_of_the_delta() {
    let f = Fixture::new(marker);
    let dir = f.new_graft("a");
    f.run(&[
        "run",
        "a",
        "--",
        "sh",
        "-c",
        "cd web && test -f node_modules/.modules.yaml",
    ])
    .assert()
    .success();
    assert!(!dir.join("web/.pnpm-store").exists());
    f.run(&["status", "a"])
        .assert()
        .success()
        .stdout(predicate::str::contains("node_modules").not());
}

#[test]
fn doctor_names_each_dependency_tree_its_manager_and_its_store() {
    let f = Fixture::new(marker);
    let store = f.store.path().display().to_string();
    f.run(&["doctor"]).assert().success().stdout(
        predicate::str::contains("web/node_modules: pnpm (pnpm@10.18.3)")
            .and(predicate::str::contains(store.clone()))
            .and(predicate::str::contains("(trusted)")),
    );
    let json = f.run(&["doctor", "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(v["dependency_trees"][0]["manager"], "pnpm");
    assert_eq!(v["dependency_trees"][0]["trusted"], true);
    assert_eq!(v["dependency_trees"][0]["store"], store);
}

#[test]
fn doctor_says_a_missing_store_would_be_rebuilt() {
    let f = Fixture::new(|_: &Path| "storeDir: /nonexistent/pnpm/store/v10\n".to_owned());
    f.run(&["doctor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("store not here"));
}

/// Real pnpm, when it is installed: a script in a graft that cloned
/// `node_modules` runs, and pnpm does not treat the cloned tree as stale.
#[test]
fn a_pnpm_script_runs_inside_a_graft_that_cloned_node_modules() {
    if Command::new("pnpm").arg("--version").output().is_err() {
        assert!(
            std::env::var_os("GRAFT_E2E_REQUIRE_PNPM").is_none(),
            "pnpm is required but missing"
        );
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let p = repo.path();
    git(p, &["init", "-q", "-b", "main"]);
    std::fs::write(p.join(".gitignore"), "node_modules/\ndist/\n").unwrap();
    std::fs::create_dir_all(p.join("web/src")).unwrap();
    std::fs::write(
        p.join("web/package.json"),
        "{\"name\":\"web\",\"private\":true,\"scripts\":{\"build\":\"node build.js\"}}\n",
    )
    .unwrap();
    std::fs::write(
        p.join("web/build.js"),
        "require('node:fs').writeFileSync('dist.txt', 'built')\n",
    )
    .unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "web"]);
    let install = Command::new("pnpm")
        .args(["install", "--ignore-scripts"])
        .current_dir(p.join("web"))
        .output()
        .unwrap();
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    graft(home.path())
        .args(["init"])
        .current_dir(p)
        .assert()
        .success();
    graft(home.path())
        .args(["new", "a", "--clone-ignored", "web/node_modules"])
        .current_dir(p)
        .assert()
        .success();
    graft(home.path())
        .args(["run", "a", "--", "sh", "-c", "cd web && pnpm run build"])
        .current_dir(p)
        .assert()
        .success();
    let built = graft(home.path())
        .args(["path", "a"])
        .current_dir(p)
        .output()
        .unwrap();
    let dir = PathBuf::from(String::from_utf8_lossy(&built.stdout).trim());
    assert!(dir.join("web/dist.txt").is_file(), "the script did not run");
}
