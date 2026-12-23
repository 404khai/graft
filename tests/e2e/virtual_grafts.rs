//! Virtual grafts (FUSE on Linux, NFS on macOS) and graftd, driven through
//! the `graft` binary.
//!
//! Tests that mount need Linux with `--features fuse-tests` and
//! `GRAFT_TEST_FUSE=1`, or macOS with `--features nfs-tests` and
//! `GRAFT_TEST_NFS=1`. The rest run everywhere.

use std::path::{Path, PathBuf};

use predicates::prelude::*;

use crate::{git_repo, graft};

/// `graftd`, built next to `graft` by `cargo build --workspace`.
fn graftd() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_graft"))
        .parent()
        .unwrap()
        .join("graftd");
    assert!(
        path.is_file(),
        "{} is missing; run `cargo build --workspace` first",
        path.display()
    );
    path
}

/// A `graft` command that starts this build's `graftd`.
fn graft_d(home: &Path) -> assert_cmd::Command {
    let mut cmd = graft(home);
    cmd.env("GRAFTD", graftd()).env_remove("GRAFT_FS");
    cmd
}

/// Stops the test's graftd however the test ends.
struct Daemon<'a>(&'a Path);

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        let _ = graft_d(self.0).args(["daemon", "stop"]).output();
    }
}

#[test]
fn rejects_an_unknown_backend() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .current_dir(repo.path())
        .arg("init")
        .assert()
        .success();
    graft(home.path())
        .current_dir(repo.path())
        .args(["new", "x"])
        .env("GRAFT_FS", "zfs")
        .assert()
        .failure()
        .stderr(predicate::str::contains("GRAFT_FS"))
        .stderr(predicate::str::contains("unknown filesystem backend"));
    graft(home.path())
        .current_dir(repo.path())
        .args(["new", "x", "--backend", "zfs"])
        .assert()
        .failure();
}

#[test]
fn daemon_status_when_not_running() {
    let home = tempfile::tempdir().unwrap();
    graft_d(home.path())
        .args(["daemon", "status"])
        .assert()
        .success()
        .stdout("graftd is not running\n");
}

#[cfg(not(target_os = "linux"))]
#[test]
fn fuse_grafts_are_refused_off_linux_and_leave_nothing() {
    let home = tempfile::tempdir().unwrap();
    let _daemon = Daemon(home.path());
    let repo = git_repo();
    graft(home.path())
        .current_dir(repo.path())
        .arg("init")
        .assert()
        .success();
    graft_d(home.path())
        .current_dir(repo.path())
        .args(["new", "v", "--backend", "fuse"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("fuse needs Linux"));
    graft_d(home.path())
        .current_dir(repo.path())
        .arg("ls")
        .assert()
        .success()
        .stdout(predicate::str::contains("No grafts"));
    // The daemon was started on demand and is reachable.
    graft_d(home.path())
        .args(["daemon", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("running"));
    let refs = std::process::Command::new("git")
        .args(["for-each-ref", "refs/graft"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(refs.stdout.is_empty(), "a failed graft new left a pin ref");
}

/// Bud refuses reflink grafts, which it would have to clone (ADR 0013), and
/// leaves nothing behind. (Ring and rewind work on them, ADR 0038: see
/// `reflink_rings_snapshot_and_rewind_the_working_tree`.)
#[test]
fn bud_refuses_reflink_grafts() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .current_dir(repo.path())
        .arg("init")
        .assert()
        .success();
    graft(home.path())
        .current_dir(repo.path())
        .args(["new", "r", "--backend", "reflink"])
        .assert()
        .success();
    graft(home.path())
        .current_dir(repo.path())
        .args(["bud", "r", "s"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("reflink backend"));
    graft(home.path())
        .current_dir(repo.path())
        .args(["ring", "r", "--list"])
        .assert()
        .success()
        .stdout("graft r: no rings\n");
    graft(home.path())
        .current_dir(repo.path())
        .arg("ls")
        .assert()
        .success()
        .stdout(predicate::str::contains(" s ").not());
}

#[cfg(any(
    all(feature = "fuse-tests", target_os = "linux"),
    all(feature = "nfs-tests", target_os = "macos")
))]
#[allow(clippy::print_stderr)] // Timings and skipped comparisons belong in CI logs.
mod fuse {
    use std::path::Path;
    use std::process::Command;
    use std::time::Instant;

    use predicates::prelude::*;

    use super::{Daemon, graft_d};
    use crate::git;

    /// This platform's virtual backend.
    const BACKEND: &str = if cfg!(target_os = "linux") {
        "fuse"
    } else {
        "nfs"
    };

    fn require_fuse() {
        let var = if cfg!(target_os = "linux") {
            "GRAFT_TEST_FUSE"
        } else {
            "GRAFT_TEST_NFS"
        };
        assert_eq!(
            std::env::var(var).as_deref(),
            Ok("1"),
            "virtual graft tests need {var}=1 and a mountable {BACKEND}"
        );
    }

    fn init(home: &Path, repo: &Path) {
        graft_d(home)
            .current_dir(repo)
            .arg("init")
            .assert()
            .success();
    }

    fn new_fuse(home: &Path, repo: &Path, name: &str) -> std::path::PathBuf {
        graft_d(home)
            .current_dir(repo)
            .args(["new", name, "--backend", BACKEND])
            .assert()
            .success()
            .stdout(predicate::str::contains("virtual"));
        let out = graft_d(home)
            .current_dir(repo)
            .args(["path", name])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().into()
    }

    /// Runs git in `dir`, isolated from the user's config.
    fn git_out(dir: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Graft Test")
            .env("GIT_AUTHOR_EMAIL", "test@graft.invalid")
            .env("GIT_COMMITTER_NAME", "Graft Test")
            .env("GIT_COMMITTER_EMAIL", "test@graft.invalid")
            .output()
            .unwrap()
    }

    fn git_ok(dir: &Path, args: &[&str]) -> String {
        let o = git_out(dir, args);
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }

    /// `graft ls --json` reports the mounted graft's HEAD and commits
    /// ahead, and does not call it stale.
    fn assert_ls_json(home: &Path, repo: &Path, path: &Path) {
        let out = graft_d(home)
            .current_dir(repo)
            .args(["ls", "--json", "--no-disk"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let ls: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let row = &ls["grafts"][0];
        assert_eq!(row["backend"], BACKEND, "{row}");
        assert_eq!(row["branch"], "graft/v", "{row}");
        assert_eq!(
            row["head"],
            git_ok(path, &["rev-parse", "HEAD"]).trim(),
            "{row}"
        );
        assert_eq!(row["ahead"], 0, "{row}");
        assert_eq!(row["stale"], false, "{row}");
    }

    /// ADR 0036: with `[git] worktrees = true`, a virtual graft is a locked
    /// git worktree of Root whose `.git` is a file served by the mount.
    #[test]
    fn registered_virtual_graft_is_a_locked_git_worktree() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("config.toml"), "[git]\nworktrees = true\n").unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "v");

        let list = git_ok(repo.path(), &["worktree", "list", "--porcelain"]);
        assert!(
            list.contains("branch refs/heads/graft-live/v/live\n"),
            "{list}"
        );
        assert!(list.contains("locked graft: virtual graft"), "{list}");
        let admin = repo
            .path()
            .join(".git/worktrees/graft-v")
            .canonicalize()
            .unwrap();
        assert!(
            !admin.join("index").exists(),
            "the index waits for first use"
        );
        let link = std::fs::read_to_string(path.join(".git")).unwrap();
        assert_eq!(link, format!("gitdir: {}\n", admin.display()));
        assert!(path.join(".git").is_file());
        assert!(
            std::fs::write(path.join(".git"), "x").is_err(),
            ".git is read-only through the mount"
        );
        assert_eq!(git_ok(&path, &["status", "--porcelain"]), "");
        assert!(admin.join("index").is_file());

        // A commit inside lands on the graft's branch in Root.
        std::fs::write(path.join("README.md"), "changed\n").unwrap();
        git_ok(&path, &["commit", "-q", "-am", "feat: change"]);
        assert_eq!(
            git_ok(
                repo.path(),
                &["log", "-1", "--format=%s", "graft-live/v/live"]
            )
            .trim(),
            "feat: change"
        );
        assert_eq!(git_ok(&path, &["status", "--porcelain"]), "");

        // git will not remove a mount; graft prune does, after asking.
        let removed = git_out(repo.path(), &["worktree", "remove", path.to_str().unwrap()]);
        assert!(!removed.status.success());
        assert_eq!(
            std::fs::read_to_string(path.join("README.md")).unwrap(),
            "changed\n"
        );
        // Restarting graftd remounts it with the same git state.
        graft_d(home.path())
            .args(["daemon", "stop"])
            .assert()
            .success();
        graft_d(home.path())
            .current_dir(repo.path())
            .arg("ls")
            .assert()
            .success();
        assert_eq!(git_ok(&path, &["status", "--porcelain"]), "");
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("is on no other branch in Root"));
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v", "--force"])
            .assert()
            .success();
        let list = git_ok(repo.path(), &["worktree", "list", "--porcelain"]);
        assert_eq!(list.matches("worktree ").count(), 1, "{list}");
        assert_eq!(
            git_ok(repo.path(), &["for-each-ref", "--format=%(refname)"]).trim(),
            "refs/heads/main"
        );
        assert!(!repo.path().join(".git/worktrees").exists());
    }

    /// `graft daemon stop` returns only once graftd has unmounted and
    /// exited, so the next command starts a fresh graftd that remounts the
    /// graft, instead of reaching the one still stopping (#58).
    #[test]
    fn daemon_stop_returns_once_graftd_has_exited() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "v");
        for _ in 0..5 {
            graft_d(home.path())
                .args(["daemon", "stop"])
                .assert()
                .success();
            let lock = std::fs::OpenOptions::new()
                .write(true)
                .open(home.path().join("run/graftd.lock"))
                .unwrap();
            assert!(
                lock.try_lock().is_ok(),
                "graftd still holds its lock after `graft daemon stop` returned"
            );
            lock.unlock().unwrap();
            graft_d(home.path())
                .current_dir(repo.path())
                .arg("ls")
                .assert()
                .success();
            assert!(
                std::fs::read_dir(&path).unwrap().next().is_some(),
                "the graft was not remounted"
            );
        }
    }

    /// graftd counted requests of each of `ops` (ADR 0033).
    fn assert_counted(home: &Path, ops: &[&str]) {
        let out = graft_d(home).args(["stats", "--json"]).output().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["running"], true, "{v}");
        let seen: Vec<&str> = v["ops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["op"].as_str().unwrap())
            .collect();
        for op in ops {
            assert!(seen.contains(op), "no {op} counted in {v}");
        }
    }

    #[test]
    fn full_lifecycle_leaves_nothing_behind() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "v");
        assert_eq!(
            std::fs::read_to_string(path.join("README.md")).unwrap(),
            "hello\n"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["status", "v"])
            .assert()
            .success()
            .stdout(predicate::str::contains("nothing changed"));

        // Writes land in the graft's delta, never in Root.
        std::fs::write(path.join("README.md"), "changed\n").unwrap();
        std::fs::write(path.join("new.txt"), "new\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(repo.path().join("README.md")).unwrap(),
            "hello\n"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .arg("ls")
            .assert()
            .success()
            .stdout(predicate::str::is_match(r"v\s+[0-9a-f]{7}\s+live\s+2\s").unwrap());
        assert_ls_json(home.path(), repo.path(), &path);
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["status", "v"])
            .assert()
            .success()
            .stdout(predicate::str::contains("  M README.md\n  A new.txt\n"));
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["diff", "v"])
            .assert()
            .success()
            .stdout(predicate::str::contains("-hello\n+changed\n"));
        // The journaled writes replay to the stored delta (ADR 0032).
        graft_d(home.path())
            .current_dir(repo.path())
            .arg("fsck")
            .assert()
            .success()
            .stdout(predicate::str::contains("no problems found"));
        assert_counted(home.path(), &["write", "lookup"]);
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["log", "v"])
            .assert()
            .success()
            .stdout(predicate::str::contains("write").and(predicate::str::contains("create")));

        // Prune refuses to lose the changes, unless forced.
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("changes since base"));
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v", "--force"])
            .assert()
            .success()
            .stdout("Pruned graft v\n");
        assert!(!path.exists());
        let mounts = path.parent().unwrap();
        let left: Vec<_> = std::fs::read_dir(mounts).unwrap().flatten().collect();
        assert!(left.is_empty(), "prune left {left:?}");
        let root_dir = mounts.parent().unwrap();
        let files: Vec<_> = ["blobs", "grafts"]
            .iter()
            .flat_map(|d| walk_files(&root_dir.join(d)))
            .collect();
        assert_eq!(
            files,
            Vec::<std::path::PathBuf>::new(),
            "prune left blobs or graft state"
        );
        let refs = Command::new("git")
            .args(["for-each-ref", "refs/graft"])
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&refs.stdout),
            "",
            "prune left a pin ref"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .arg("ls")
            .assert()
            .stdout(predicate::str::contains("No grafts"));
    }

    fn run(home: &Path, repo: &Path, args: &[&str]) -> String {
        let out = graft_d(home).current_dir(repo).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "graft {args:?} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// AGENTS.md Phase 9: bud forks a graft's delta, ring checkpoints it,
    /// rewind restores it and can be undone, and pruning a graft keeps the
    /// blobs its bud uses.
    #[test]
    fn bud_ring_and_rewind_round_trip() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        init(h, r);
        let v = new_fuse(h, r, "v");
        std::fs::write(v.join("a.txt"), "a\n").unwrap();
        assert!(run(h, r, &["ring", "v", "before"]).contains("as before (op "));
        assert!(run(h, r, &["ring", "v", "--list"]).starts_with("before "));
        std::fs::write(v.join("b.txt"), "b\n").unwrap();
        std::fs::write(v.join("README.md"), "changed\n").unwrap();
        let after = run(h, r, &["status", "v"]);

        // The bud sees everything the source wrote, and diverges from it.
        assert!(run(h, r, &["bud", "v", "w"]).contains("Budded graft w from v"));
        let w = std::path::PathBuf::from(run(h, r, &["path", "w"]).trim());
        for (f, c) in [
            ("a.txt", "a\n"),
            ("b.txt", "b\n"),
            ("README.md", "changed\n"),
        ] {
            assert_eq!(std::fs::read_to_string(w.join(f)).unwrap(), c, "{f}");
        }
        std::fs::write(w.join("only-w.txt"), "w\n").unwrap();
        assert!(!v.join("only-w.txt").exists());

        // Rewind restores the ring; Root and the bud are untouched.
        let out = run(h, r, &["rewind", "v", "before"]);
        let undo = out.rsplit(' ').next().unwrap().trim().to_owned();
        assert!(undo.starts_with("undo-"), "{out}");
        assert_eq!(std::fs::read_to_string(v.join("a.txt")).unwrap(), "a\n");
        assert!(!v.join("b.txt").exists());
        assert_eq!(
            std::fs::read_to_string(v.join("README.md")).unwrap(),
            "hello\n"
        );
        assert!(w.join("b.txt").exists());
        assert!(!r.join("a.txt").exists());
        assert!(run(h, r, &["log", "v"]).contains("rewind"));

        // Re-applying returns exactly to the state before the rewind.
        run(h, r, &["rewind", "v", &undo]);
        assert_eq!(run(h, r, &["status", "v"]), after);
        assert_eq!(std::fs::read_to_string(v.join("b.txt")).unwrap(), "b\n");

        // Pruning the source keeps the blobs the bud uses.
        run(h, r, &["prune", "v", "--force"]);
        assert_eq!(std::fs::read_to_string(w.join("a.txt")).unwrap(), "a\n");
        assert_eq!(std::fs::read_to_string(w.join("b.txt")).unwrap(), "b\n");
        run(h, r, &["prune", "w", "--force"]);
        let blobs = walk_files(&w.parent().unwrap().parent().unwrap().join("blobs"));
        assert_eq!(blobs, Vec::<std::path::PathBuf>::new(), "blobs left");
    }

    /// AGENTS.md Phase 9 target: bud of a graft with 1,000 changed files
    /// in < 200 ms. Reported, not asserted (a target).
    #[test]
    fn bud_time_with_a_thousand_changed_files() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        init(h, r);
        let v = new_fuse(h, r, "src");
        std::fs::create_dir(v.join("many")).unwrap();
        for i in 0..1000 {
            std::fs::write(v.join(format!("many/f{i}.txt")), format!("{i}\n")).unwrap();
        }
        let mut times = Vec::new();
        for i in 0..3 {
            let name = format!("bud-{i}");
            let start = Instant::now();
            run(h, r, &["bud", "src", &name]);
            times.push(start.elapsed());
            let b = std::path::PathBuf::from(run(h, r, &["path", &name]).trim());
            assert_eq!(
                std::fs::read_to_string(b.join("many/f999.txt")).unwrap(),
                "999\n"
            );
        }
        times.sort();
        eprintln!(
            "graft bud, 1,000 changed files ({BACKEND}): {times:?}, median {:?}",
            times[1]
        );
    }

    /// AGENTS.md Phase 10: `graft run` in a virtual graft confines the
    /// command to the mount and tags its op log rows with the run session.
    #[test]
    fn run_tags_the_op_log_and_stays_in_the_mount() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        init(h, r);
        let v = new_fuse(h, r, "v");
        let escape = r.join("escape.txt");
        let script = format!(
            "echo $GRAFT_RUN; echo run > ran.txt && ! (echo x > '{}' 2>/dev/null)",
            escape.display()
        );
        let session = run(h, r, &["run", "v", "--", "sh", "-c", &script]);
        let session = session.trim();
        assert_eq!(session.len(), 32, "{session}");
        assert_eq!(std::fs::read_to_string(v.join("ran.txt")).unwrap(), "run\n");
        assert!(!escape.exists());
        let log = run(h, r, &["log", "v"]);
        let line = log.lines().find(|l| l.contains("ran.txt")).unwrap();
        assert!(line.ends_with(&format!("[run:{session}]")), "{log}");
        // Writes after the run are not attributed to it.
        std::fs::write(v.join("later.txt"), "later\n").unwrap();
        let log = run(h, r, &["log", "v"]);
        let line = log.lines().find(|l| l.contains("later.txt")).unwrap();
        assert!(!line.contains("[run:"), "{log}");
    }

    /// AGENTS.md Phase 12: Radar reads virtual grafts' changes from their
    /// delta and finds a same-function overlap with a reflink graft.
    #[test]
    fn radar_sees_virtual_and_reflink_grafts() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        std::fs::write(
            r.join("lib.py"),
            "def f():\n    return 1\n\n\ndef g():\n    return 2\n",
        )
        .unwrap();
        crate::git(r, &["add", "lib.py"]);
        crate::git(r, &["commit", "-qm", "lib"]);
        init(h, r);
        let v = new_fuse(h, r, "v");
        run(h, r, &["new", "w", "--backend", "reflink"]);
        let w = std::path::PathBuf::from(run(h, r, &["path", "w"]).trim());
        std::fs::write(
            v.join("lib.py"),
            "def f():\n    return 10\n\n\ndef g():\n    return 2\n",
        )
        .unwrap();
        std::fs::write(
            w.join("lib.py"),
            "def f():\n    return 11\n\n\ndef g():\n    return 2\n",
        )
        .unwrap();
        let out = run(h, r, &["radar", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["overlaps"][0]["level"], "symbol", "{out}");
        assert_eq!(v["overlaps"][0]["grafts"], serde_json::json!(["v", "w"]));
        assert_eq!(v["overlaps"][0]["symbols"], serde_json::json!(["f"]));
        // Hunk detail comes from the delta for a virtual graft and from the
        // working tree for a reflink one, and reads the same either way.
        assert_eq!(v["overlaps"][0]["hunks"]["verdict"], "overlaps", "{out}");
        for side in ["v", "w"] {
            let graft = v["overlaps"][0]["hunks"]["grafts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["graft"] == side)
                .unwrap_or_else(|| panic!("{side} in {out}"));
            assert_eq!(
                graft["ranges"],
                serde_json::json!([{"start": 2, "end": 2}]),
                "{out}"
            );
        }
    }

    /// AGENTS.md Phase 13: a virtual graft integrates from its delta into
    /// a branch of Root, as ordinary git history.
    #[test]
    fn a_virtual_graft_integrates() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        crate::git(r, &["config", "user.name", "Graft Test"]);
        crate::git(r, &["config", "user.email", "test@graft.invalid"]);
        crate::git(r, &["branch", "land"]);
        init(h, r);
        let v = new_fuse(h, r, "v");
        std::fs::write(v.join("README.md"), "from a virtual graft\n").unwrap();
        std::fs::write(v.join("added.txt"), "added\n").unwrap();
        let report = run(h, r, &["integrate", "v", "--onto", "land"]);
        assert!(report.contains("landed   v → land"), "{report}");
        let show = |spec: &str| {
            let o = Command::new("git")
                .args(["show", spec])
                .current_dir(r)
                .output()
                .unwrap();
            String::from_utf8(o.stdout).unwrap()
        };
        assert_eq!(show("land:README.md"), "from a virtual graft\n");
        assert_eq!(show("land:added.txt"), "added\n");
        let fsck = Command::new("git")
            .args(["fsck", "--strict"])
            .current_dir(r)
            .status()
            .unwrap();
        assert!(fsck.success());
        run(h, r, &["prune", "v"]);
    }

    /// A write that has not been flushed yet lives in the mount and not in
    /// the delta: on NFS the bytes are in the client's page cache, on FUSE
    /// they are in graftd's staging file of a file still open. Landing must
    /// carry them all the same (ADR 0068).
    #[test]
    fn a_write_in_an_open_file_is_landed() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        crate::git(r, &["config", "user.name", "Graft Test"]);
        crate::git(r, &["config", "user.email", "test@graft.invalid"]);
        crate::git(r, &["branch", "land"]);
        init(h, r);
        let v = new_fuse(h, r, "v");
        // Written and left open: no close has made the file's bytes visible
        // to the delta.
        let mut open = std::fs::File::create(v.join("pending.txt")).unwrap();
        std::io::Write::write_all(&mut open, b"still open\n").unwrap();
        let report = run(h, r, &["integrate", "v", "--onto", "land"]);
        assert!(report.contains("landed   v → land"), "{report}");
        drop(open);
        let show = |spec: &str| {
            let o = Command::new("git")
                .args(["show", spec])
                .current_dir(r)
                .output()
                .unwrap();
            String::from_utf8(o.stdout).unwrap()
        };
        assert_eq!(
            show("land:pending.txt"),
            "still open\n",
            "landing dropped a write the client had not flushed"
        );
        run(h, r, &["prune", "v"]);
    }

    /// AGENTS.md Phase 13: a live virtual graft sees Root's new head after
    /// `graft rebase`, keeping its own changes; replay stays exact.
    #[test]
    fn a_virtual_graft_rebases_onto_a_new_head() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        crate::git(r, &["config", "user.name", "Graft Test"]);
        crate::git(r, &["config", "user.email", "test@graft.invalid"]);
        std::fs::write(r.join("a.txt"), "a\n").unwrap();
        std::fs::write(r.join("b.txt"), "b\n").unwrap();
        crate::git(r, &["add", "-A"]);
        crate::git(r, &["commit", "-qm", "files"]);
        crate::git(r, &["branch", "land"]);
        init(h, r);
        let v = new_fuse(h, r, "v");
        std::fs::write(v.join("a.txt"), "a from v\n").unwrap();
        std::fs::create_dir(v.join("new")).unwrap();
        std::fs::write(v.join("new/v.txt"), "v\n").unwrap();
        run(h, r, &["ring", "v", "before"]);
        let git_status = |dir: &Path| {
            let o = Command::new("git")
                .args(["status", "--porcelain"])
                .current_dir(dir)
                .output()
                .unwrap();
            String::from_utf8(o.stdout).unwrap()
        };
        assert!(git_status(&v).contains("a.txt"));
        // Another graft lands a change to b.txt.
        run(
            h,
            r,
            &["new", "w", "--backend", "reflink", "--from", "land"],
        );
        let other = std::path::PathBuf::from(run(h, r, &["path", "w"]).trim());
        std::fs::write(other.join("b.txt"), "b from w\n").unwrap();
        run(h, r, &["integrate", "w", "--onto", "land"]);

        let out = run(h, r, &["rebase", "v", "--onto", "land"]);
        assert!(out.contains("Rebased graft v onto land"), "{out}");
        assert_eq!(
            std::fs::read_to_string(v.join("a.txt")).unwrap(),
            "a from v\n"
        );
        assert_eq!(std::fs::read_to_string(v.join("new/v.txt")).unwrap(), "v\n");
        assert_eq!(
            std::fs::read_to_string(v.join("b.txt")).unwrap(),
            "b from w\n"
        );
        let status = run(h, r, &["status", "v"]);
        assert!(
            status.contains("a.txt") && !status.contains("b.txt"),
            "{status}"
        );
        let gs = git_status(&v);
        assert!(gs.contains("a.txt") && !gs.contains("b.txt"), "{gs}");
        assert!(run(h, r, &["log", "v"]).contains("rebase"));
        let o = graft_d(h)
            .current_dir(r)
            .args(["rewind", "v", "before"])
            .output()
            .unwrap();
        assert!(!o.status.success());
        assert!(String::from_utf8_lossy(&o.stderr).contains("predates its last rebase"));
        // And it integrates cleanly on top.
        run(h, r, &["integrate", "v", "--onto", "land"]);
    }

    /// ADR 0054: a rebase tombstones the sidecar a deleted file leaves
    /// behind, so the graft's view matches the target's intent.
    #[test]
    fn a_virtual_rebase_drops_the_sidecar_of_a_deleted_script() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        std::fs::create_dir(r.join("game")).unwrap();
        std::fs::write(r.join("game/foo.gd"), "extends Node\n").unwrap();
        std::fs::write(r.join("game/foo.gd.uid"), "uid://abc\n").unwrap();
        std::fs::write(r.join("b.txt"), "b\n").unwrap();
        crate::git(r, &["add", "-A"]);
        crate::git(r, &["commit", "-qm", "game"]);
        crate::git(r, &["branch", "land"]);
        init(h, r);
        let v = new_fuse(h, r, "v");
        std::fs::remove_file(v.join("game/foo.gd")).unwrap();
        // Root moves the target under v while v is mounted.
        crate::git(r, &["checkout", "-q", "land"]);
        std::fs::write(r.join("b.txt"), "b from Root\n").unwrap();
        crate::git(r, &["commit", "-qam", "chore: move the target"]);
        crate::git(r, &["checkout", "-q", "main"]);

        let out = run(h, r, &["rebase", "v", "--onto", "land"]);
        assert!(
            out.contains("sidecar dropped with game/foo.gd: game/foo.gd.uid"),
            "{out}"
        );
        assert!(
            !v.join("game/foo.gd.uid").exists(),
            "the stale sidecar is gone"
        );
        let status = run(h, r, &["status", "v"]);
        assert!(status.contains("D game/foo.gd.uid"), "{status}");
    }

    /// AGENTS.md Phase 14: admission rejects a write to a symbol another
    /// live graft claims, names that graft, and journals nothing.
    #[test]
    fn a_write_to_a_claimed_symbol_is_refused() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        let lib = "def total():\n    return 1\n\n\ndef other():\n    return 2\n";
        std::fs::write(r.join("lib.py"), lib).unwrap();
        crate::git(r, &["add", "lib.py"]);
        crate::git(r, &["commit", "-qm", "lib"]);
        init(h, r);
        run(h, r, &["new", "holder", "--backend", "reflink"]);
        run(h, r, &["claim", "holder", "lib.py::total"]);
        let v = new_fuse(h, r, "v");
        // Changing an unclaimed symbol is fine.
        std::fs::write(v.join("lib.py"), lib.replace("return 2", "return 3")).unwrap();
        run(h, r, &["status", "v"]);
        assert!(run(h, r, &["diff", "v"]).contains("+    return 3"));
        // Changing the claimed one is refused when graftd journals it.
        std::fs::write(v.join("lib.py"), lib.replace("return 1", "return 10")).unwrap();
        run(h, r, &["status", "v"]);
        let claims = run(h, r, &["claims"]);
        assert!(
            claims.contains("lib.py: rejected: lib.py::total is claimed by graft holder"),
            "{claims}"
        );
        let diff = run(h, r, &["diff", "v"]);
        assert!(
            !diff.contains("return 10"),
            "a refused write was journaled: {diff}"
        );
    }

    /// A claim on a directory covers files created under it later: a
    /// sibling graft's new file there is refused and named (ADR 0090).
    #[test]
    fn a_new_file_under_a_claimed_directory_is_refused() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let (h, r) = (home.path(), repo.path());
        std::fs::create_dir_all(r.join("internal/security")).unwrap();
        std::fs::write(r.join("internal/security/note.md"), "note\n").unwrap();
        std::fs::write(r.join("docs.md"), "docs\n").unwrap();
        crate::git(r, &["add", "-A"]);
        crate::git(r, &["commit", "-qm", "dir"]);
        init(h, r);
        run(h, r, &["new", "holder", "--backend", "reflink"]);
        let claimed = run(h, r, &["claim", "holder", "internal/security"]);
        assert!(claimed.contains("every file under it"), "{claimed}");
        let v = new_fuse(h, r, "v");
        // A file the claim's directory did not have when it was made: the
        // create itself is refused, so nothing is journaled.
        let refused = std::fs::write(v.join("internal/security/limits.md"), "limits\n")
            .expect_err("a write under another graft's directory claim");
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
        let claims = run(h, r, &["claims"]);
        assert!(
            claims.contains(
                "internal/security/limits.md: rejected: internal/security/ is claimed by graft holder"
            ),
            "{claims}"
        );
        let diff = run(h, r, &["diff", "v"]);
        assert!(
            !diff.contains("limits"),
            "a refused write was journaled: {diff}"
        );
        // A file beside a claimed file is a different file: no conflict.
        std::fs::write(v.join("other.md"), "other\n").unwrap();
        run(h, r, &["status", "v"]);
        assert!(
            !run(h, r, &["claims"]).contains("other.md: rejected"),
            "a sibling file must not collide"
        );
    }

    fn walk_files(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk_files(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    fn daemon_pid(home: &Path) -> String {
        let status = graft_d(home).args(["daemon", "status"]).output().unwrap();
        let status = String::from_utf8(status.stdout).unwrap();
        status
            .split("(pid ")
            .nth(1)
            .and_then(|s| s.split(')').next())
            .unwrap()
            .to_owned()
    }

    fn kill9(pid: &str) {
        assert!(
            Command::new("kill")
                .args(["-9", pid])
                .status()
                .unwrap()
                .success()
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    /// AGENTS.md Phase 6: `kill -9` of graftd mid-write loses at most the
    /// in-flight operation, and the delta is consistent on restart.
    #[test]
    fn a_crash_mid_write_loses_at_most_the_operation_in_flight() {
        use std::io::Write as _;
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "crash");
        // Completed operations.
        std::fs::write(path.join("done.txt"), "done\n").unwrap();
        std::fs::create_dir(path.join("dir")).unwrap();
        // A file still open for writing when the daemon dies.
        let mut open = std::fs::File::create(path.join("open.txt")).unwrap();
        open.write_all(b"written before the crash\n").unwrap();
        // The macOS NFS client may keep writes in its own cache until close
        // or fsync; fsync sends them to graftd, which has not journaled them
        // yet when it is killed. (On FUSE writes reach graftd at once, and an
        // fsync would journal the file, skipping the recovery path.)
        #[cfg(target_os = "macos")]
        open.sync_data().unwrap();
        kill9(&daemon_pid(home.path()));
        drop(open);
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["status", "crash"])
            .assert()
            .success()
            .stdout(
                predicate::str::contains("A done.txt").and(predicate::str::contains("A open.txt")),
            );
        assert_eq!(
            std::fs::read_to_string(path.join("done.txt")).unwrap(),
            "done\n"
        );
        assert!(path.join("dir").is_dir());
        assert_eq!(
            std::fs::read_to_string(path.join("open.txt")).unwrap(),
            "written before the crash\n"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "crash", "--force"])
            .assert()
            .success();
    }

    /// A virtual create whose layer build fails leaves nothing behind,
    /// including the graftd it had to start (ADR 0025); a graftd serving
    /// other grafts keeps running.
    #[test]
    fn a_failed_create_stops_the_graftd_it_started() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let r = repo.path();
        std::fs::write(
            r.join("graft.toml"),
            "[[layer]]\npath = \"deps\"\ninputs = [\"deps.lock\"]\nbuild = 'exit 3'\n",
        )
        .unwrap();
        std::fs::write(r.join("deps.lock"), "v1\n").unwrap();
        git(r, &["add", "-A"]);
        git(r, &["commit", "-qm", "layer"]);
        init(home.path(), r);
        graft_d(home.path())
            .current_dir(r)
            .arg("trust")
            .assert()
            .success();
        let status = || {
            let out = graft_d(home.path())
                .args(["daemon", "status"])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(status(), "graftd is not running\n");
        graft_d(home.path())
            .current_dir(r)
            .args(["new", "x", "--backend", BACKEND])
            .assert()
            .failure()
            .stderr(predicate::str::contains("build `exit 3` failed"));
        assert_eq!(status(), "graftd is not running\n");
        // With another graft mounted, a failed create leaves graftd running.
        let other = crate::git_repo();
        init(home.path(), other.path());
        new_fuse(home.path(), other.path(), "kept");
        graft_d(home.path())
            .current_dir(r)
            .args(["new", "y", "--backend", BACKEND])
            .assert()
            .failure();
        assert_ne!(status(), "graftd is not running\n");
        graft_d(home.path())
            .current_dir(other.path())
            .args(["prune", "kept"])
            .assert()
            .success();
        assert_ne!(status(), "graftd is not running\n");
    }

    /// An overwrite of a base file (on NFS: a truncating SETATTR, then
    /// WRITEs, journaled together once the file goes idle; ADR 0023) that
    /// graftd is killed before journaling keeps its new contents.
    #[test]
    fn a_crash_before_an_overwrite_is_journaled_keeps_it() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "overwrite");
        // Truncates the existing file, writes, and closes (which sends the
        // writes to graftd), well inside the idle period.
        std::fs::write(path.join("README.md"), "rewritten\n").unwrap();
        kill9(&daemon_pid(home.path()));
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["status", "overwrite"])
            .assert()
            .success()
            .stdout(predicate::str::contains("M README.md"));
        assert_eq!(
            std::fs::read_to_string(path.join("README.md")).unwrap(),
            "rewritten\n"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "overwrite", "--force"])
            .assert()
            .success();
    }

    #[test]
    fn a_restarted_daemon_remounts_grafts() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "survivor");
        std::fs::write(path.join("kept.txt"), "kept\n").unwrap();
        kill9(&daemon_pid(home.path()));
        // The mount is stale until a command restarts graftd.
        assert!(std::fs::read_to_string(path.join("README.md")).is_err());
        graft_d(home.path())
            .current_dir(repo.path())
            .arg("ls")
            .assert()
            .success()
            .stdout(predicate::str::contains("survivor"));
        assert_eq!(
            std::fs::read_to_string(path.join("README.md")).unwrap(),
            "hello\n"
        );
        assert_eq!(
            std::fs::read_to_string(path.join("kept.txt")).unwrap(),
            "kept\n"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "survivor", "--force"])
            .assert()
            .success();
    }

    #[test]
    fn exec_remounts_a_virtual_graft_after_daemon_stop() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "exec");
        std::fs::write(path.join("kept.txt"), "kept\n").unwrap();
        graft_d(home.path())
            .args(["daemon", "stop"])
            .assert()
            .success();
        assert!(!path.join("README.md").is_file());
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["exec", "exec", "--", "cat", "kept.txt"])
            .assert()
            .success()
            .stdout("kept\n");
    }

    #[test]
    fn prune_unmounts_lazily_when_busy() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let path = new_fuse(home.path(), repo.path(), "busy");
        let open = std::fs::File::open(path.join("README.md")).unwrap();
        // This process holds the file, so prune refuses and names it
        // (ADR 0077); `--discard` is what takes it to the busy unmount.
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "busy"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("graft busy is in use"))
            .stderr(predicate::str::contains("README.md"));
        assert!(path.exists());
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "busy", "--discard"])
            .assert()
            .success()
            .stderr(predicate::str::contains("was in use, so it was unmounted"));
        assert!(!path.exists());
        drop(open);
    }

    #[test]
    fn creation_does_not_scale_with_repo_size() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        for d in 0..100 {
            let dir = repo.path().join(format!("gen/d{d}"));
            std::fs::create_dir_all(&dir).unwrap();
            for i in 0..200 {
                std::fs::write(dir.join(format!("f{i}")), format!("{d}.{i}")).unwrap();
            }
        }
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-q", "-m", "20k files"]);
        init(home.path(), repo.path());
        // Warm graftd so its start-up is not counted.
        new_fuse(home.path(), repo.path(), "warm");
        let started = Instant::now();
        let path = new_fuse(home.path(), repo.path(), "big");
        let took = started.elapsed();
        eprintln!("graft new --backend fuse on 20k files: {took:?}");
        assert!(took.as_secs_f64() < 1.0, "{took:?}");
        assert_eq!(
            std::fs::read_to_string(path.join("gen/d99/f199")).unwrap(),
            "99.199"
        );
    }

    #[test]
    fn layers_are_built_once_and_served() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let p = repo.path();
        std::fs::write(
            p.join("graft.toml"),
            "[[layer]]\npath = \"deps\"\ninputs = [\"deps.lock\"]\nbuild = 'mkdir deps && cat deps.lock > deps/lock && echo run >> \"$GRAFT_HOME/builds\"'\n",
        )
        .unwrap();
        std::fs::write(p.join("deps.lock"), "v1\n").unwrap();
        std::fs::write(p.join(".gitignore"), "deps/\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "layer"]);
        init(home.path(), p);
        graft_d(home.path())
            .current_dir(p)
            .arg("trust")
            .assert()
            .success();
        let a = new_fuse(home.path(), p, "a");
        let b = new_fuse(home.path(), p, "b");
        for g in [&a, &b] {
            assert_eq!(
                std::fs::read_to_string(g.join("deps/lock")).unwrap(),
                "v1\n"
            );
        }
        let builds = std::fs::read_to_string(home.path().join("builds")).unwrap();
        assert_eq!(builds.lines().count(), 1, "the layer is built once");
        let scratch = a.parent().unwrap().join(".layer-build");
        let left: Vec<_> = std::fs::read_dir(&scratch)
            .map(|d| d.flatten().collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "build scratch left {left:?}");
        graft_d(home.path())
            .current_dir(p)
            .args(["gc"])
            .assert()
            .success();
        assert_eq!(
            std::fs::read_to_string(b.join("deps/lock")).unwrap(),
            "v1\n"
        );
    }

    /// `cargo check` and `tsc --noEmit` give the same result in a graft as
    /// in Root.
    #[test]
    fn type_checkers_agree_with_root() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        let p = repo.path();
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(
            p.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(
            p.join("src/lib.rs"),
            "pub fn add(a: u32, b: u32) -> u32 { a + b }\npub fn unused() { let x = 1; }\n",
        )
        .unwrap();
        std::fs::write(
            p.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            p.join("tsconfig.json"),
            "{\"compilerOptions\":{\"strict\":true,\"noEmit\":true},\"include\":[\"web\"]}\n",
        )
        .unwrap();
        std::fs::create_dir_all(p.join("web")).unwrap();
        std::fs::write(
            p.join("web/a.ts"),
            "export const n: number = 1;\nexport const s: string = n;\n",
        )
        .unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "toolchains"]);
        init(home.path(), p);
        let g = new_fuse(home.path(), p, "check");

        let run = |dir: &Path, cmd: &str, args: &[&str], target: &Path| {
            let out = Command::new(cmd)
                .args(args)
                .current_dir(dir)
                .env("CARGO_TARGET_DIR", target)
                .env("CARGO_TERM_COLOR", "never")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stderr).to_string()
                + &String::from_utf8_lossy(&out.stdout);
            // Paths differ between the two trees; the diagnostics must not.
            let text = text.replace(&dir.display().to_string(), "<dir>");
            let lines: Vec<_> = text
                .lines()
                .filter(|l| {
                    !l.contains("Finished") && !l.contains("Checking") && !l.contains("Compiling")
                })
                .map(str::to_owned)
                .collect();
            (out.status.success(), lines)
        };
        let t = tempfile::tempdir().unwrap();
        let ours = run(
            &g,
            "cargo",
            &["check", "--offline", "--locked"],
            &t.path().join("g"),
        );
        let theirs = run(
            p,
            "cargo",
            &["check", "--offline", "--locked"],
            &t.path().join("r"),
        );
        assert!(ours.0, "cargo check failed in the graft: {:?}", ours.1);
        assert_eq!(ours, theirs, "cargo check");
        assert!(
            ours.1.iter().any(|l| l.contains("unused variable")),
            "{:?}",
            ours.1
        );

        if Command::new("tsc").arg("--version").output().is_ok() {
            let ours = run(&g, "tsc", &["--noEmit", "-p", "."], t.path());
            let theirs = run(p, "tsc", &["--noEmit", "-p", "."], t.path());
            assert!(!ours.0, "the fixture has a type error");
            assert_eq!(ours, theirs, "tsc --noEmit");
        } else {
            assert!(
                std::env::var_os("GRAFT_TEST_REQUIRE_TSC").is_none(),
                "tsc is required"
            );
            eprintln!("tsc not installed; skipped the tsc comparison");
        }
    }

    /// A landed virtual graft's delta is the only copy of what was written
    /// into it after it landed, so prune names that work and refuses; one
    /// holding only what landed prunes with no flag (GRAF-29, ADR 0060).
    #[test]
    fn prune_refuses_writes_made_to_a_landed_graft() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        // A landing that needs a commit in Root runs git without our env.
        git_ok(repo.path(), &["config", "user.name", "Graft Test"]);
        git_ok(repo.path(), &["config", "user.email", "test@graft.invalid"]);
        init(home.path(), repo.path());

        // Only what landed is in its delta: nothing to ask about.
        let path = new_fuse(home.path(), repo.path(), "clean");
        std::fs::write(path.join("clean.txt"), "clean\n").unwrap();
        git_ok(&path, &["add", "-A"]);
        git_ok(&path, &["commit", "-qm", "landed"]);
        run(
            home.path(),
            repo.path(),
            &["integrate", "clean", "--onto", "land", "--create-branch"],
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "clean"])
            .assert()
            .success();

        let path = new_fuse(home.path(), repo.path(), "v");
        std::fs::write(path.join("v.txt"), "landed v\n").unwrap();
        git_ok(&path, &["add", "-A"]);
        git_ok(&path, &["commit", "-qm", "landed v"]);
        run(
            home.path(),
            repo.path(),
            &["integrate", "v", "--onto", "land"],
        );

        // `graft path` refuses a landed graft, so writes go through the mount
        // it still holds, as a process left running inside it would.
        std::fs::write(path.join("v.txt"), "landed v\nlater\n").unwrap();
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v"])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "prune discarded a landed graft's writes"
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("has landed") && err.contains("changes since it landed at"),
            "{err}"
        );
        assert!(err.contains("--discard"), "{err}");
        assert_eq!(
            std::fs::read_to_string(path.join("v.txt")).unwrap(),
            "landed v\nlater\n",
            "a refused prune touched the graft"
        );

        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", "v", "--force"])
            .assert()
            .success();
        assert!(!path.exists());
    }

    /// `graft prune --dry-run` reads a virtual graft's delta — the only copy
    /// of what it holds — decides as a real prune would, and writes nothing:
    /// no op log entry, no unmount, no file touched.
    #[test]
    fn prune_dry_run_of_a_virtual_graft_changes_nothing() {
        require_fuse();
        let home = tempfile::tempdir().unwrap();
        let _daemon = Daemon(home.path());
        let repo = crate::git_repo();
        init(home.path(), repo.path());
        let name = "dry";
        let path = new_fuse(home.path(), repo.path(), name);
        std::fs::write(path.join("README.md"), "edited\n").unwrap();
        let log = || {
            let out = graft_d(home.path())
                .current_dir(repo.path())
                .args(["log", name])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        // In pieces, then again: both must journal the write, so the dry run
        // below has nothing left of its own to flush.
        let before = log();

        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", name, "--dry-run"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            !out.status.success(),
            "a dry run must not report success for a refusal: {stdout}"
        );
        assert!(stdout.contains("would refuse"), "{stdout}");
        assert!(stdout.contains("changes since base"), "{stdout}");
        assert!(stdout.contains("frees "), "{stdout}");

        assert_eq!(before, log(), "a dry run wrote an op log entry");
        assert_eq!(
            std::fs::read_to_string(path.join("README.md")).unwrap(),
            "edited\n",
            "a dry run touched the graft"
        );
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["ls"])
            .assert()
            .success()
            .stdout(predicate::str::contains(name));

        // The decision the dry run reported is the one the real prune makes.
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", name])
            .assert()
            .failure()
            .stderr(predicate::str::contains("would lose"));
    }
}
