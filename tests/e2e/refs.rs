//! `graft ref`, `graft compare` and `graft diff --against` (ADR 0081).
//!
//! Creating a ref graft, comparing against it and reading it need a virtual
//! filesystem: Linux with `--features fuse-tests` and `GRAFT_TEST_FUSE=1`,
//! or macOS with `--features nfs-tests` and `GRAFT_TEST_NFS=1`. The
//! refusals that happen before anything is mounted run everywhere.

use std::path::{Path, PathBuf};

use predicates::prelude::*;

use crate::{git, graft};

/// Read-only filesystem: `EROFS`, which is 30 on Linux and macOS alike.
const EROFS: i32 = 30;
/// Permission denied, 13 on Linux and macOS alike.
const EACCES: i32 = 13;

/// Whether `err` is the read-only view refusing a change. On Linux FUSE
/// answers `EROFS` for every one of them; the macOS NFS client reports the
/// server's refusal as `EACCES` for some operations instead (`graft ref`
/// never writes either way, which the tests check separately). ADR 0081.
fn refused(err: &std::io::Error, what: &str) -> bool {
    let refused = match err.raw_os_error() {
        Some(EROFS) => true,
        Some(EACCES) => cfg!(target_os = "macos"),
        _ => false,
    };
    assert!(refused, "{what} was not refused: {err:?}");
    true
}

/// A repository whose `check.sh` fails only while `app.txt` says `broken`,
/// with a tag `good` on the commit where it passes.
fn fixture() -> (tempfile::TempDir, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    std::fs::write(
        repo.path().join("check.sh"),
        "#!/bin/sh\nif grep -q broken app.txt; then echo 'FAIL check.sh > app is broken'; exit 1; fi\necho 'ok'\n",
    )
    .unwrap();
    std::fs::set_permissions(
        repo.path().join("check.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(repo.path().join("app.txt"), "ok\n").unwrap();
    std::fs::write(repo.path().join(".gitignore"), "deps/\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-q", "-m", "check"]);
    git(repo.path(), &["tag", "good"]);
    graft(home.path())
        .current_dir(repo.path())
        .arg("init")
        .assert()
        .success();
    (home, repo)
}

#[test]
fn a_ref_of_a_revision_that_does_not_exist_is_refused_by_name() {
    let (home, repo) = fixture();
    graft(home.path())
        .current_dir(repo.path())
        .args(["ref", "no-such-branch"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no-such-branch"))
        .stderr(predicate::str::contains("does not resolve"));
}

#[test]
fn diff_against_needs_a_named_graft() {
    let (home, repo) = fixture();
    graft(home.path())
        .current_dir(repo.path())
        .args(["diff", "--against", "good"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("name the graft"));
}

#[cfg(any(
    all(target_os = "linux", feature = "fuse-tests"),
    all(target_os = "macos", feature = "nfs-tests")
))]
mod mounting {
    use super::*;

    /// `graftd`, built next to `graft` by `cargo build --workspace`.
    fn graftd() -> PathBuf {
        let path = Path::new(env!("CARGO_BIN_EXE_graft"))
            .parent()
            .unwrap()
            .join("graftd");
        assert!(path.is_file(), "{} is missing", path.display());
        path
    }

    /// A `graft` command that starts this build's `graftd`.
    fn graft_d(home: &Path) -> assert_cmd::Command {
        let mut cmd = graft(home);
        cmd.env("GRAFTD", graftd()).env_remove("GRAFT_FS");
        cmd
    }

    fn require_fuse() {
        let var = if cfg!(target_os = "linux") {
            "GRAFT_TEST_FUSE"
        } else {
            "GRAFT_TEST_NFS"
        };
        assert_eq!(
            std::env::var(var).as_deref(),
            Ok("1"),
            "these tests need {var}=1 and a mountable filesystem"
        );
    }

    /// Stops the test's graftd however the test ends. Declared after the
    /// home it names, so it is dropped first.
    struct Daemon<'a>(&'a Path);

    impl Drop for Daemon<'_> {
        fn drop(&mut self) {
            let _ = graft_d(self.0).args(["daemon", "stop"]).output();
        }
    }

    /// A Root with one reflink graft `work` beside it.
    fn setup() -> (tempfile::TempDir, tempfile::TempDir) {
        require_fuse();
        let (home, repo) = fixture();
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["new", "work"])
            .assert()
            .success();
        (home, repo)
    }

    fn ref_path(home: &Path, repo: &Path, rev: &str) -> String {
        let out = graft_d(home)
            .current_dir(repo)
            .args(["ref", rev])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "graft ref {rev}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(stdout.lines().count(), 1, "stdout was {stdout:?}");
        stdout.trim_end().to_owned()
    }

    /// The ref graft's name, from its path.
    fn ref_name(path: &str) -> String {
        Path::new(path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    fn work_path(home: &Path, repo: &Path) -> PathBuf {
        let out = graft_d(home)
            .current_dir(repo)
            .args(["path", "work"])
            .output()
            .unwrap();
        PathBuf::from(String::from_utf8(out.stdout).unwrap().trim_end())
    }

    fn compare(home: &Path, repo: &Path, extra: &[&str]) -> std::process::Output {
        let mut args = vec!["compare", "work", "--against", "good"];
        args.extend_from_slice(extra);
        graft_d(home)
            .current_dir(repo)
            .args(&args)
            .output()
            .unwrap()
    }

    /// Two `graft ref`s of one revision that cross between the name check
    /// and the insert both get that revision's graft (KHA-20). The loser
    /// is parked there by `GRAFT_TEST_REF_RACE_HOLD`, which is what makes
    /// the interleaving certain instead of occasional.
    #[test]
    fn two_refs_of_one_revision_that_cross_share_one_graft() {
        let (home, repo) = setup();
        let _daemon = Daemon(home.path());
        let hold = tempfile::tempdir().unwrap();
        let loser = std::process::Command::new(env!("CARGO_BIN_EXE_graft"))
            .current_dir(repo.path())
            .env("GRAFT_HOME", home.path())
            .env("GRAFTD", graftd())
            .env_remove("GRAFT_FS")
            .env("GRAFT_TEST_REF_RACE_HOLD", hold.path())
            .args(["ref", "good", "--json"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let checked = hold.path().join("checked");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !checked.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the held graft ref never reached its insert"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The winner creates the ref graft while the loser is parked.
        let winner = ref_path(home.path(), repo.path(), "good");
        std::fs::write(hold.path().join("go"), b"").unwrap();
        let out = loser.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "the lost race failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["created"], false, "{json}");
        assert_eq!(json["name"].as_str().unwrap(), ref_name(&winner), "{json}");
        assert_eq!(
            json["path"].as_str().unwrap(),
            winner,
            "the two refs made different trees for one revision"
        );
        assert!(Path::new(&winner).join("app.txt").is_file());
    }

    #[test]
    fn ref_prints_one_path_and_finds_it_again() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let first = ref_path(home.path(), repo.path(), "good");
        assert!(Path::new(&first).join("app.txt").is_file());
        let second = ref_path(home.path(), repo.path(), "good");
        assert_eq!(first, second, "the same revision must give the same path");

        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["ref", "good", "--json"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["created"], false, "the second call found it there");
        assert_eq!(json["read_only"], true);
        assert_eq!(json["ref"], "good");
        assert_eq!(json["path"], first.as_str());
        assert_eq!(json["base"].as_str().unwrap().len(), 40);
        assert_eq!(json["name"].as_str().unwrap(), ref_name(&first));
        assert_ne!(json["backend"], "reflink", "a ref graft is virtual");
        drop(daemon);
    }

    #[test]
    fn a_ref_graft_is_read_only_in_the_kernel() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let path = PathBuf::from(ref_path(home.path(), repo.path(), "good"));
        for (what, err) in [
            (
                "creating a file",
                std::fs::write(path.join("new.txt"), "x").unwrap_err(),
            ),
            (
                "writing a file",
                std::fs::write(path.join("app.txt"), "changed\n").unwrap_err(),
            ),
            (
                "removing a file",
                std::fs::remove_file(path.join("app.txt")).unwrap_err(),
            ),
            (
                "creating a directory",
                std::fs::create_dir(path.join("dir")).unwrap_err(),
            ),
            (
                "renaming a file",
                std::fs::rename(path.join("app.txt"), path.join("moved.txt")).unwrap_err(),
            ),
        ] {
            refused(&err, what);
        }
        assert_eq!(
            std::fs::read_to_string(path.join("app.txt")).unwrap(),
            "ok\n"
        );
        drop(daemon);
    }

    #[test]
    fn every_command_that_changes_a_graft_refuses_a_ref_graft() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let name = ref_name(&ref_path(home.path(), repo.path(), "good"));
        let out = tempfile::tempdir().unwrap();
        let cases: Vec<Vec<String>> = vec![
            vec!["run".into(), name.clone(), "--".into(), "true".into()],
            vec!["claim".into(), name.clone(), "app.txt".into()],
            vec![
                "materialize".into(),
                name.clone(),
                "--dir".into(),
                out.path().display().to_string(),
            ],
            vec![
                "import".into(),
                name.clone(),
                "--branch".into(),
                "somewhere".into(),
            ],
            vec!["rebase".into(), name.clone()],
            vec!["bud".into(), name.clone(), "other".into()],
            vec!["ring".into(), name.clone()],
            vec!["integrate".into(), name.clone()],
        ];
        for args in cases {
            graft_d(home.path())
                .current_dir(repo.path())
                .args(&args)
                .assert()
                .failure()
                .stderr(predicate::str::contains("read-only"))
                .stderr(predicate::str::contains("graft compare"));
        }
        drop(daemon);
    }

    #[test]
    fn a_moved_ref_is_a_new_graft_and_the_old_one_stays() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let before = ref_path(home.path(), repo.path(), "good");
        std::fs::write(repo.path().join("app.txt"), "second\n").unwrap();
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-q", "-m", "second"]);
        git(repo.path(), &["tag", "-f", "good"]);
        let after = ref_path(home.path(), repo.path(), "good");
        assert_ne!(before, after, "a moved ref must not reuse the path");
        assert_eq!(
            std::fs::read_to_string(Path::new(&after).join("app.txt")).unwrap(),
            "second\n"
        );
        assert_eq!(
            std::fs::read_to_string(Path::new(&before).join("app.txt")).unwrap(),
            "ok\n",
            "the old ref graft must still serve what it served"
        );

        // The old one is reclaimable, and leaves nothing behind.
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["prune", &ref_name(&before)])
            .assert()
            .success();
        assert!(!Path::new(&before).exists(), "{before} was left behind");

        let listing = graft_d(home.path())
            .current_dir(repo.path())
            .args(["ls", "--json", "--no-disk"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&listing.stdout).unwrap();
        let refs: Vec<&str> = json["refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(refs, [ref_name(&after).as_str()]);
        let names: Vec<&str> = json["grafts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["work"], "ref grafts are listed separately");
        drop(daemon);
    }

    #[test]
    fn compare_says_whose_failure_it_is() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let work = work_path(home.path(), repo.path());

        // The graft breaks what the pristine side passes: yours.
        std::fs::write(work.join("app.txt"), "broken\n").unwrap();
        let out = compare(home.path(), repo.path(), &["--", "./check.sh"]);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("verdict: yours"), "{stdout}");
        assert!(
            stdout.contains("only work: check.sh > app is broken"),
            "{stdout}"
        );
        assert!(stdout.contains("exit   1"), "{stdout}");
        assert!(stdout.contains("exit   0"), "{stdout}");
        assert!(stdout.contains("ref-"), "both paths are printed: {stdout}");

        // Repaired: both pass.
        std::fs::write(work.join("app.txt"), "ok\n").unwrap();
        let out = compare(home.path(), repo.path(), &["--", "./check.sh"]);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(0), "{stdout}");
        assert!(stdout.contains("verdict: both pass"), "{stdout}");
        drop(daemon);
    }

    #[test]
    fn a_failure_on_both_sides_is_pre_existing() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        // A commit where the check fails, tagged, and the graft working
        // from a tree that fails the same way.
        std::fs::write(repo.path().join("app.txt"), "broken\n").unwrap();
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-q", "-m", "broken"]);
        git(repo.path(), &["tag", "broken"]);
        let work = work_path(home.path(), repo.path());
        // The graft is at the base where `check.sh` passes; make it fail
        // the same way as the tagged commit.
        std::fs::write(work.join("app.txt"), "broken\n").unwrap();
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["compare", "work", "--against", "broken", "--", "./check.sh"])
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(0), "{stdout}");
        assert!(stdout.contains("verdict: pre-existing"), "{stdout}");
        assert!(
            stdout.contains("not work's"),
            "the verdict must say whose it is not: {stdout}"
        );
        drop(daemon);
    }

    #[test]
    fn the_verdict_is_available_as_json() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let work = work_path(home.path(), repo.path());
        std::fs::write(work.join("app.txt"), "broken\n").unwrap();
        let out = compare(home.path(), repo.path(), &["--json", "--", "./check.sh"]);
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["verdict"], "yours");
        assert_eq!(json["graft"]["exit_code"], 1);
        assert_eq!(json["ref"]["exit_code"], 0);
        assert_eq!(json["ref"]["ref"], "good");
        assert_eq!(json["ref"]["read_only"], true);
        assert_eq!(
            json["graft"]["signature"],
            serde_json::json!(["check.sh > app is broken"])
        );
        assert_eq!(json["only_graft"].as_array().unwrap().len(), 1);
        assert!(json["normalised"].as_str().unwrap().contains("timing"));
        drop(daemon);
    }

    #[test]
    fn compare_leaves_no_disposable_copy_behind() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        compare(home.path(), repo.path(), &["--", "./check.sh"]);
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["ls", "--json", "--no-disk"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        for g in json["grafts"].as_array().unwrap() {
            let name = g["name"].as_str().unwrap();
            assert!(!name.starts_with("cmp-"), "{name} was left behind");
        }
        let mounts = home
            .path()
            .join("roots")
            .join(
                std::fs::read_dir(home.path().join("roots"))
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .file_name(),
            )
            .join("mounts");
        for entry in std::fs::read_dir(&mounts).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with("cmp-"), "{name} was left mounted");
        }
        drop(daemon);
    }

    #[test]
    fn compare_refuses_a_ref_graft_as_the_workspace() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let name = ref_name(&ref_path(home.path(), repo.path(), "good"));
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["compare", &name, "--", "true"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("read-only ref graft"));
        drop(daemon);
    }

    #[test]
    fn diff_against_shows_the_delta_over_a_pristine_base() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let work = work_path(home.path(), repo.path());
        std::fs::write(work.join("app.txt"), "changed\n").unwrap();
        std::fs::write(work.join("added.txt"), "new\n").unwrap();
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["diff", "work", "--against", "good"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("+changed"), "{stdout}");
        assert!(stdout.contains("+new"), "{stdout}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains("against good at"), "{stderr}");
        drop(daemon);
    }

    #[test]
    fn clone_ignored_directories_are_served_read_only_from_root() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        std::fs::create_dir(repo.path().join("deps")).unwrap();
        std::fs::write(repo.path().join("deps/lib.txt"), "dep\n").unwrap();
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["ref", "good", "--clone-ignored", "deps"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let path = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim_end());
        assert_eq!(
            std::fs::read_to_string(path.join("deps/lib.txt")).unwrap(),
            "dep\n"
        );
        let err = std::fs::write(path.join("deps/lib.txt"), "mine\n").unwrap_err();
        refused(&err, "writing an overlaid directory");
        assert_eq!(
            std::fs::read_to_string(repo.path().join("deps/lib.txt")).unwrap(),
            "dep\n",
            "the directory Root serves read-only must be untouched"
        );
        // Asking for the same commit with other overlays is refused rather
        // than silently serving something else.
        graft_d(home.path())
            .current_dir(repo.path())
            .args(["ref", "good"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("different --clone-ignored"));
        drop(daemon);
    }

    #[test]
    fn a_ref_graft_is_not_a_live_graft_for_radar() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        let name = ref_name(&ref_path(home.path(), repo.path(), "good"));
        let out = graft_d(home.path())
            .current_dir(repo.path())
            .args(["radar"])
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            !stdout.contains(&name),
            "radar showed a ref graft: {stdout}"
        );
        drop(daemon);
    }

    #[test]
    fn compare_runs_the_pristine_side_in_a_writable_copy() {
        let (home, repo) = setup();
        let daemon = Daemon(home.path());
        // A command that writes into its own tree passes on both sides
        // because the pristine side runs in a writable copy of the ref, not
        // in the read-only ref graft itself.
        let work = work_path(home.path(), repo.path());
        std::fs::write(work.join("writes.sh"), "#!/bin/sh\necho x > built.txt\n").unwrap();
        std::fs::set_permissions(
            work.join("writes.sh"),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        std::fs::write(
            repo.path().join("writes.sh"),
            "#!/bin/sh\necho x > built.txt\n",
        )
        .unwrap();
        std::fs::set_permissions(
            repo.path().join("writes.sh"),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-q", "-m", "writes"]);
        git(repo.path(), &["tag", "-f", "good"]);
        let out = compare(home.path(), repo.path(), &["--", "./writes.sh"]);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("verdict: both pass"), "{stdout}");
        drop(daemon);
    }
}
