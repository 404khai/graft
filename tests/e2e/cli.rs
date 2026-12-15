use predicates::prelude::*;

use crate::graft;

#[test]
fn version_prints_the_package_version() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .arg("--version")
        .assert()
        .success()
        .stdout(format!("graft {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_doctor() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("doctor"));
}

/// `graft integrate --help` documents the `[integrate] test` gate, so the
/// note on an ungated landing is discoverable from the command itself.
#[test]
fn integrate_help_documents_the_test_gate() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .args(["integrate", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "[integrate]\n  test = \"cargo test -q\"",
        ))
        .stdout(predicate::str::contains("graft trust"))
        .stdout(predicate::str::contains("graft integrate auth api"));
}

#[test]
fn no_arguments_prints_help_and_fails() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage: graft"));
}

#[test]
fn unknown_subcommand_fails() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path()).arg("worktree").assert().failure();
}

#[test]
fn graftd_reports_its_version() {
    // The daemon binary lives in another package; only check it when built.
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_graft")).with_file_name("graftd");
    if !exe.exists() {
        return;
    }
    assert_cmd::Command::new(exe)
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("graftd "));
}

/// A caller's `$GRAFT_REQUEST_ID` is on every log line of the command
/// (ADR 0031); an unsafe one is ignored with a warning.
#[test]
fn log_lines_carry_the_request_id() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    let out = graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .env("GRAFT_LOG", "debug")
        .env("GRAFT_REQUEST_ID", "script-42")
        .assert()
        .success()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(out).unwrap();
    assert!(stderr.contains("request=script-42"), "{stderr}");

    let out = graft(home.path())
        .arg("root")
        .current_dir(repo.path())
        .env("GRAFT_REQUEST_ID", "bad id")
        .assert()
        .success()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(out).unwrap();
    assert!(stderr.contains("ignoring GRAFT_REQUEST_ID"), "{stderr}");
}

#[test]
fn stats_without_a_daemon_says_so() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .arg("stats")
        .assert()
        .success()
        .stdout(predicate::str::contains("graftd is not running"));
    assert!(
        !home.path().join("run").exists(),
        "stats must not start graftd"
    );
}

/// `graft doctor | head -0`: a reader that goes away early gets no error
/// on stderr, and the exit status a shell shows for `SIGPIPE`.
#[test]
fn closed_stdout_exits_quietly() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::fake_repo();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_graft"))
        .env("GRAFT_HOME", home.path())
        .env_remove("GRAFT_LOG")
        .arg("doctor")
        .arg(repo.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(141));
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}
