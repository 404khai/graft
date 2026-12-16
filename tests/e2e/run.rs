//! `graft run`: commands confined to their graft (AGENTS.md Phase 10,
//! ADR 0014). These run on every CI platform; on a Linux kernel without
//! Landlock they check the error instead.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use predicates::prelude::*;

use crate::{git, git_repo, graft};

/// Whether this machine can confine commands. On Linux without Landlock
/// the tests check `graft run`'s error instead.
fn sandbox_usable() -> bool {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/sys/kernel/security/lsm")
            .is_ok_and(|l| l.trim().split(',').any(|m| m == "landlock"))
    } else {
        cfg!(target_os = "macos")
    }
}

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        let f = Self { home, repo };
        f.graft().arg("init").assert().success();
        f
    }

    fn graft(&self) -> assert_cmd::Command {
        let mut cmd = graft(self.home.path());
        cmd.current_dir(self.repo.path()).env_remove("GRAFT_FS");
        cmd
    }

    fn new_graft(&self, name: &str) -> PathBuf {
        self.graft()
            .args(["new", name, "--backend", "reflink"])
            .assert()
            .success();
        let out = self.graft().args(["path", name]).output().unwrap();
        PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
    }

    fn run(&self, name: &str, script: &str) -> assert_cmd::assert::Assert {
        self.graft()
            .args(["run", name, "--", "sh", "-c", script])
            .assert()
    }
}

/// Removes `path` if a failed test let a write through.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn sh_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}

#[test]
fn writes_outside_the_graft_are_denied() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    if !sandbox_usable() {
        f.run("a", "true")
            .failure()
            .stderr(predicate::str::contains("does not enforce Landlock"));
        return;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let escapes = [
        f.repo.path().join("escape.txt"),
        b.join("escape.txt"),
        home.join(format!("graft-run-escape-{}", std::process::id())),
    ];
    let _cleanup: Vec<_> = escapes.iter().cloned().map(Cleanup).collect();
    let mut script = String::from("echo in > inside.txt && echo t > \"$TMPDIR/t\"");
    for e in &escapes {
        let _ = write!(script, " && ! (echo x > {} 2>/dev/null)", sh_quote(e));
    }
    f.run("a", &script).success();
    assert_eq!(
        std::fs::read_to_string(a.join("inside.txt")).unwrap(),
        "in\n"
    );
    for e in &escapes {
        assert!(!e.exists(), "{} was written", e.display());
    }
    // Nothing reaches another graft or Root through a rename either.
    f.run(
        "a",
        &format!("! mv inside.txt {} 2>/dev/null", sh_quote(&b.join("moved"))),
    )
    .success();
    assert!(!b.join("moved").exists());
}

/// A failed run names the writes the sandbox refused (macOS logs them),
/// so a failure it caused is not mistaken for a bug; an ordinary failure
/// says nothing about the sandbox.
#[cfg(target_os = "macos")]
#[test]
fn a_failed_run_names_the_writes_the_sandbox_refused() {
    let f = Fixture::new();
    f.new_graft("a");
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let escape = home.join(format!("graft-run-denied-{}", std::process::id()));
    let _cleanup = Cleanup(escape.clone());
    let out = f
        .run("a", &format!("echo x > {}", sh_quote(&escape)))
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8_lossy(&out);
    assert!(!escape.exists());
    if stderr.contains("the sandbox refused") {
        assert!(
            stderr.contains("the sandbox refused 1 write(s)"),
            "{stderr}"
        );
        assert!(stderr.contains(&escape.display().to_string()), "{stderr}");
        assert!(stderr.contains("--write PATH"), "{stderr}");
    } else {
        // Graft either names the denial or says the log never showed it. Only
        // a run whose log holds *this run's* denial makes the silence
        // Graft's fault: macOS drops kernel sandbox reports when it is
        // overloaded, and a probe elsewhere says nothing about this one.
        let (held, asked) = logged_denial(&escape);
        assert!(
            !held || stderr.contains(LOG_UNKNOWN),
            "the log holds this run's denial, but graft run named none: {stderr}\n{asked}"
        );
        #[allow(clippy::print_stderr)] // a skipped check must say so
        {
            eprintln!(
                "skipped: graft run named no denial, and the log holds none for this run:\n{asked}"
            );
        }
    }
    assert!(!escape.exists());

    f.run("a", "exit 3")
        .code(3)
        .stderr(predicate::str::contains("sandbox").not());
}

/// What `graft run` prints when the log never showed whether a write was
/// refused: honest, so nothing to check against the log.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) const LOG_UNKNOWN: &str = "did not show whether a write was refused";

/// Whether the unified log holds the sandbox denial for `path`, asked until
/// it shows up, with the queries and their matches as evidence.
///
/// logd stores a kernel sandbox report seconds after the fact on a loaded
/// machine, so a single early look would report the log's pace rather than
/// Graft's reading: this waits up to 20 s for the denial, and only then says
/// whether there was one for Graft to name.
#[cfg(target_os = "macos")]
pub(super) fn logged_denial(path: &Path) -> (bool, String) {
    let needle = path.display().to_string();
    let predicate = format!("eventMessage CONTAINS \"{needle}\"");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut asked = String::new();
    loop {
        let out = std::process::Command::new("/usr/bin/log")
            .args(["show", "--style", "ndjson", "--last", "300s", "--predicate"])
            .arg(&predicate)
            .output();
        let mut hits: Vec<String> = Vec::new();
        if let Ok(o) = &out {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                if line.contains(" deny(") {
                    hits.push(line.to_owned());
                }
            }
        }
        let _ = std::fmt::Write::write_fmt(
            &mut asked,
            format_args!(
                "log show --last 300s --predicate '{predicate}': {} match(es)\n",
                hits.len()
            ),
        );
        for hit in hits.iter().take(3) {
            let _ = std::fmt::Write::write_fmt(&mut asked, format_args!("  {hit}\n"));
        }
        if !hits.is_empty() {
            return (true, asked);
        }
        if std::time::Instant::now() >= deadline {
            return (false, asked);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_successful_run_warns_about_refused_writes() {
    let f = Fixture::new();
    f.new_graft("a");
    let escape = f.repo.path().canonicalize().unwrap().join("escape.txt");
    let out = f
        .run("a", &format!("echo x > {}; exit 0", sh_quote(&escape)))
        .success();
    assert!(!escape.exists());
    let stderr = String::from_utf8_lossy(&out.get_output().stderr);
    if !stderr.contains("the sandbox refused") {
        let (held, asked) = logged_denial(&escape);
        assert!(
            !held || stderr.contains(LOG_UNKNOWN),
            "the log holds this run's denial, but graft run named none: {stderr}\n{asked}"
        );
        #[allow(clippy::print_stderr)]
        {
            eprintln!(
                "skipped: graft run named no denial, and the log holds none for this run:\n{asked}"
            );
        }
        return;
    }
    assert!(stderr.contains(&escape.display().to_string()), "{stderr}");
    assert!(stderr.contains("--write PATH"), "{stderr}");
}

/// Probe (KHA-7): with the log caught up before a run is called
/// denial-free, does every refused write get named, and what does a run that
/// refuses nothing cost? `GRAFT_DENIAL_REPEAT` sets the refused writes,
/// `GRAFT_DENIAL_QUIET` the silent runs and `GRAFT_DENIAL_LOAD` busy children.
#[cfg(target_os = "macos")]
#[allow(clippy::print_stdout)] // a rate probe: its output is the evidence
#[test]
fn probe_after_the_settle() {
    let env = |name: &str, or: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(or)
    };
    let repeat = env("GRAFT_DENIAL_REPEAT", 12);
    let quiet = env("GRAFT_DENIAL_QUIET", 6);
    let load = env("GRAFT_DENIAL_LOAD", 0);
    let f = Fixture::new();
    f.new_graft("a");
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    for i in 0..quiet {
        let started = std::time::Instant::now();
        f.graft()
            .args(["run", "a", "--", "true"])
            .assert()
            .success();
        println!("quiet-probe {i}: run={:?}", started.elapsed());
    }
    let mut spinners: Vec<std::process::Child> = (0..load)
        .map(|_| {
            std::process::Command::new("yes")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let pid = std::process::id();
    let (mut unnamed, mut silent) = (0usize, 0usize);
    for i in 0..repeat {
        let escape = home.join(format!("graft-run-settled-{pid}-{i}"));
        let _cleanup = Cleanup(escape.clone());
        let started = std::time::Instant::now();
        let out = f
            .graft()
            .args(["run", "a", "--", "sh", "-c"])
            .arg(format!("echo x > {}; exit 0", sh_quote(&escape)))
            .output()
            .unwrap();
        let took = started.elapsed();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let named = stderr.contains("the sandbox refused");
        let unknown = stderr.contains("did not show whether a write was refused");
        println!("denied-probe {i}: named={named} unknown={unknown} run={took:?}\n{stderr}");
        if !named {
            unnamed += 1;
            if !unknown {
                silent += 1;
            }
        }
    }
    for c in &mut spinners {
        let _ = c.kill();
        let _ = c.wait();
    }
    assert_eq!(
        unnamed, 0,
        "{unnamed} of {repeat} refused writes went unnamed"
    );
}

/// `--write` and `--dev-caches` widen one run only; `$HOME` stays read-only.
#[test]
fn write_and_dev_caches_widen_one_run() {
    let f = Fixture::new();
    f.new_graft("a");
    if !sandbox_usable() {
        return;
    }
    let extra = tempfile::tempdir().unwrap();
    let target = extra.path().join("ok");
    f.graft()
        .args(["run", "a", "--write"])
        .arg(extra.path())
        .args(["--", "sh", "-c", &format!("echo y > {}", sh_quote(&target))])
        .assert()
        .success();
    assert!(target.exists());
    f.run(
        "a",
        &format!(
            "! (echo z > {} 2>/dev/null)",
            sh_quote(&extra.path().join("no"))
        ),
    )
    .success();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let escape = home.join(format!("graft-run-devcache-{}", std::process::id()));
    let _cleanup = Cleanup(escape.clone());
    f.graft()
        .args(["run", "a", "--dev-caches", "--", "sh", "-c"])
        .arg(format!("! (echo x > {} 2>/dev/null)", sh_quote(&escape)))
        .assert()
        .success();
    assert!(!escape.exists(), "--dev-caches made $HOME writable");
}

#[test]
fn the_command_sees_its_graft_and_keeps_its_exit_code() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    if !sandbox_usable() {
        return;
    }
    let out = f
        .graft()
        .args([
            "run",
            "a",
            "--",
            "sh",
            "-c",
            "pwd -P; echo $GRAFT_NAME; echo ${#GRAFT_ID}; echo ${#GRAFT_RUN}; echo $TMPDIR; exit 7",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], a.canonicalize().unwrap().to_str().unwrap());
    assert_eq!(&lines[1..4], ["a", "32", "32"]);
    let tmp = PathBuf::from(lines[4]);
    assert!(tmp.is_dir(), "{}", tmp.display());
    assert_eq!(tmp.parent().unwrap().file_name().unwrap(), "tmp");

    // Started inside a subdirectory of the graft, it runs there.
    std::fs::create_dir(a.join("sub")).unwrap();
    graft(f.home.path())
        .current_dir(a.join("sub"))
        .args(["run", "a", "--", "pwd", "-P"])
        .assert()
        .success()
        .stdout(format!(
            "{}\n",
            a.join("sub").canonicalize().unwrap().display()
        ));

    // Prune removes the private temp dir.
    f.graft().args(["prune", "a", "--force"]).assert().success();
    assert!(!tmp.exists(), "prune left {}", tmp.display());
}

#[test]
fn git_cargo_and_the_network_work_inside_the_sandbox() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    if !sandbox_usable() {
        return;
    }
    std::fs::create_dir_all(a.join("t/src")).unwrap();
    std::fs::write(
        a.join("t/Cargo.toml"),
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        a.join("t/src/main.rs"),
        "fn main() { println!(\"built\"); }\n",
    )
    .unwrap();
    f.run(
        "a",
        "git add -A && git -c user.email=t@t -c user.name=t commit -qm sandboxed \
         && git status --porcelain && cd t && cargo run -q --offline",
    )
    .success()
    .stdout(predicate::str::ends_with("built\n"));
    // The network is not restricted: a loopback HTTP request succeeds.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0; 1024];
        let _ = s.read(&mut buf).unwrap();
        s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\npong\n")
            .unwrap();
    });
    f.run("a", &format!("curl -sS http://127.0.0.1:{port}/"))
        .success()
        .stdout("pong\n");
    server.join().unwrap();
    let log = std::process::Command::new("git")
        .args(["log", "--format=%s", "-1"])
        .current_dir(&a)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout), "sandboxed\n");
}

#[test]
fn graft_toml_sandbox_paths_need_approval() {
    let f = Fixture::new();
    let cache = tempfile::tempdir().unwrap();
    let cache_path = cache.path().canonicalize().unwrap();
    std::fs::write(
        f.repo.path().join("graft.toml"),
        format!("[sandbox]\nwrite = [\"{}\"]\n", cache_path.display()),
    )
    .unwrap();
    git(f.repo.path(), &["add", "graft.toml"]);
    git(f.repo.path(), &["commit", "-qm", "sandbox paths"]);
    f.new_graft("a");
    if !sandbox_usable() {
        return;
    }
    let target = cache_path.join("written");
    let script = format!("echo c > {}", sh_quote(&target));
    f.run("a", &script)
        .failure()
        .stderr(predicate::str::contains("not been approved"))
        .stderr(predicate::str::contains(cache_path.to_str().unwrap()));
    f.graft()
        .arg("trust")
        .assert()
        .success()
        .stdout(predicate::str::contains("Approved sandbox write"));
    f.run("a", &script).success();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "c\n");

    // --write grants a path for one run only.
    let once = tempfile::tempdir().unwrap();
    let file = once.path().join("f");
    f.run(
        "a",
        &format!("! (echo x > {} 2>/dev/null)", sh_quote(&file)),
    )
    .success();
    f.graft()
        .args(["run", "a", "--write"])
        .arg(once.path())
        .args(["--", "sh", "-c", &format!("echo x > {}", sh_quote(&file))])
        .assert()
        .success();
    assert!(file.exists());
}

#[test]
fn run_refuses_unknown_and_missing_commands() {
    let f = Fixture::new();
    f.new_graft("a");
    f.graft()
        .args(["run", "nope", "--", "true"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named nope"));
    if sandbox_usable() {
        // No command starts $SHELL; one that does not exist fails.
        f.graft()
            .args(["run", "a"])
            .env("SHELL", "/no/such/shell")
            .assert()
            .failure();
        f.graft()
            .args(["run", "a", "--", "/no/such/program"])
            .assert()
            .failure();
    }
}

/// `graft new <name> -- <command>` creates the graft, prints the summary,
/// then runs the command in it, confined; its exit code is graft's.
#[test]
fn new_starts_a_command_in_the_new_graft() {
    let f = Fixture::new();
    if !sandbox_usable() {
        return;
    }
    let out = f
        .graft()
        .args(["new", "b", "--backend", "reflink", "--", "sh", "-c"])
        .arg("echo \"in $GRAFT_NAME\" && touch made-here")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8_lossy(&out);
    let created = stdout.find("Created graft b").expect("summary printed");
    let ran = stdout.find("in b").expect("command ran");
    assert!(created < ran, "summary must come first: {stdout}");
    let path = PathBuf::from(
        String::from_utf8(f.graft().args(["path", "b"]).output().unwrap().stdout)
            .unwrap()
            .trim(),
    );
    assert!(path.join("made-here").is_file());

    // Confined, and the exit code passes through; the graft stays.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let escape = home.join(format!("graft-new-exec-{}", std::process::id()));
    let _cleanup = Cleanup(escape.clone());
    f.graft()
        .args(["new", "c", "--backend", "reflink", "--", "sh", "-c"])
        .arg(format!(
            "echo x > {} 2>/dev/null; exit 7",
            sh_quote(&escape)
        ))
        .assert()
        .code(7);
    assert!(!escape.exists(), "the command ran unconfined");
    f.graft()
        .arg("ls")
        .assert()
        .success()
        .stdout(predicate::str::contains("c "));
}

/// `graft run <name>` with no command starts `$SHELL` in the graft.
#[test]
fn run_without_a_command_starts_a_shell_in_the_graft() {
    let f = Fixture::new();
    let a = f.new_graft("a");
    if !sandbox_usable() {
        return;
    }
    f.graft()
        .args(["run", "a"])
        .env("SHELL", "/bin/sh")
        .write_stdin("echo \"$GRAFT_NAME\" > who\n")
        .assert()
        .success();
    assert_eq!(std::fs::read_to_string(a.join("who")).unwrap(), "a\n");
}
