//! `graft prune` refuses while a process is working in the graft (GRAF-40).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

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

    fn path(&self, name: &str) -> PathBuf {
        let out = self.run(&["path", name]).success();
        PathBuf::from(
            String::from_utf8(out.get_output().stdout.clone())
                .unwrap()
                .trim_end(),
        )
    }
}

/// A process kept alive for the length of a test, killed when it drops.
struct Alive(Child);

impl Alive {
    /// `sh -c <script>`, run in `cwd`.
    fn spawn(cwd: &Path, script: &str) -> Self {
        let child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let alive = Self(child);
        // Wait until the shell has its working directory and its files open.
        // Without /proc (macOS) there is nothing to wait for but the `exec`.
        if std::fs::read_dir(format!("/proc/{}", alive.0.id())).is_ok() {
            for _ in 0..100 {
                if let Ok(entries) = std::fs::read_dir(format!("/proc/{}", alive.0.id()))
                    && entries.count() > 2
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        } else {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        alive
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn prune_refuses_while_a_process_works_in_the_graft() {
    let s = Setup::new();
    s.run(&["new", "busy"]).success();
    let path = s.path("busy");
    let holder = Alive::spawn(&path, "exec sleep 60");

    s.run(&["prune", "busy"])
        .failure()
        .stderr(predicate::str::contains("graft busy is in use"))
        .stderr(predicate::str::contains(format!("pid {}", holder.0.id())))
        .stderr(predicate::str::contains("working directory"))
        .stderr(predicate::str::contains(path.to_str().unwrap()))
        .stderr(predicate::str::contains("--discard"));
    assert!(
        path.join("src/lib.rs").exists(),
        "a refused prune must not touch anything"
    );

    drop(holder);
    s.run(&["prune", "busy"])
        .success()
        .stdout("Pruned graft busy\n");
    assert!(!path.exists());
}

/// The process's working directory is elsewhere; one file it holds open is
/// in the graft, which is enough to lose it.
#[test]
fn prune_refuses_while_a_process_holds_a_file_open_in_the_graft() {
    let s = Setup::new();
    s.run(&["new", "held"]).success();
    let path = s.path("held");
    let elsewhere = tempfile::tempdir().unwrap();
    let holder = Alive::spawn(
        elsewhere.path(),
        &format!(
            "exec 3<{}; exec sleep 60",
            path.join("src/lib.rs").display()
        ),
    );

    s.run(&["prune", "held"])
        .failure()
        .stderr(predicate::str::contains("graft held is in use"))
        .stderr(predicate::str::contains(format!("pid {}", holder.0.id())))
        .stderr(predicate::str::contains("open file"))
        .stderr(predicate::str::contains("src/lib.rs"));
    assert!(path.exists());

    drop(holder);
    s.run(&["prune", "held"]).success();
}

/// A dry run says the graft is in use, names the pid and its command, and
/// leaves everything where it is.
#[test]
fn prune_dry_run_names_a_process_working_in_the_graft() {
    let s = Setup::new();
    s.run(&["new", "busy"]).success();
    let path = s.path("busy");
    let holder = Alive::spawn(&path, "exec sleep 60");

    s.run(&["prune", "busy", "--dry-run"])
        .failure()
        .stdout(predicate::str::contains("would refuse"))
        .stdout(predicate::str::contains(format!("pid {}", holder.0.id())))
        // Linux reads the command line, macOS the command name from `lsof`.
        .stdout(predicate::str::contains("(sleep"))
        .stdout(predicate::str::contains("working directory"))
        .stdout(predicate::str::contains(path.to_str().unwrap()));

    let out = s.run(&["prune", "busy", "--dry-run", "--json"]);
    let json: serde_json::Value =
        serde_json::from_slice(&out.failure().get_output().stdout).unwrap();
    assert_eq!(json["grafts"][0]["decision"], "refuse");
    assert_eq!(json["grafts"][0]["code"], "graft_in_use");
    assert_eq!(json["grafts"][0]["processes"][0]["pid"], holder.0.id());
    assert!(
        json["grafts"][0]["processes"][0]["command"]
            .as_str()
            .unwrap()
            .contains("sleep"),
        "{json}"
    );
    assert!(
        path.join("src/lib.rs").exists(),
        "a dry run touched the graft"
    );

    drop(holder);
    s.run(&["prune", "busy", "--dry-run"])
        .success()
        .stdout(predicate::str::contains("would prune"));
    assert!(path.exists());
}

/// `--discard` is the override, and it removes the tree anyway.
#[test]
fn prune_discards_a_graft_a_process_is_working_in() {
    let s = Setup::new();
    s.run(&["new", "busy"]).success();
    let path = s.path("busy");
    let _holder = Alive::spawn(&path, "exec sleep 60");

    s.run(&["prune", "busy", "--discard", "--wait"])
        .success()
        .stdout("Pruned graft busy\n");
    assert!(!path.exists());
}

/// A graft nothing holds prunes exactly as before, and says nothing.
#[test]
fn prune_of_a_graft_nothing_holds_is_unchanged() {
    let s = Setup::new();
    s.run(&["new", "free"]).success();
    let path = s.path("free");
    s.run(&["prune", "free"])
        .success()
        .stdout("Pruned graft free\n")
        .stderr(predicate::str::is_empty());
    assert!(!path.exists());
}

/// When the check cannot look, prune says so instead of claiming the tree is
/// free, and still prunes: a warning is not a refusal.
#[test]
fn prune_says_so_when_in_use_cannot_be_checked() {
    let s = Setup::new();
    s.run(&["new", "busy"]).success();
    let path = s.path("busy");
    let _holder = Alive::spawn(&path, "exec sleep 60");

    s.cmd(&["prune", "busy"])
        .env("GRAFT_INUSE_SCANNER", "off")
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "could not check whether a process is working in graft busy",
        ));
}

/// The `lsof` reading, which every other test here reaches only through the
/// `/proc` one on Linux. On macOS `lsof` is the only reading, so the tests
/// above already run it.
#[test]
fn prune_names_a_process_found_by_lsof() {
    if cfg!(target_os = "macos") {
        return;
    }
    if Command::new("lsof")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        // Nothing to compare on a machine without it.
        return;
    }
    let s = Setup::new();
    s.run(&["new", "busy"]).success();
    let path = s.path("busy");
    let holder = Alive::spawn(&path, "exec sleep 60");

    s.cmd(&["prune", "busy"])
        .env("GRAFT_INUSE_SCANNER", "lsof")
        .assert()
        .failure()
        .stderr(predicate::str::contains("graft busy is in use"))
        .stderr(predicate::str::contains(format!("pid {}", holder.0.id())));
}
