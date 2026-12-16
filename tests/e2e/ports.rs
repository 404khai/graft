//! `graft ports`: the TCP ports graft processes listen on, and `--free`
//! (GRAF-45).

use std::io::BufRead;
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
        std::fs::write(repo.path().join("a.txt"), "a\n").unwrap();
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

    /// The port `--free` would hand out, asked from `--from`.
    fn free(&self, from: u16) -> u16 {
        let out = self
            .run(&["ports", "--free", "--from", &from.to_string()])
            .success();
        let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
        stdout
            .trim()
            .parse()
            .unwrap_or_else(|e| panic!("--free printed {stdout:?}: {e}"))
    }
}

/// A process listening on a loopback port for the length of a test, killed
/// when it drops. `python3` is on every CI runner and in the images the
/// other suites use.
struct Listener {
    child: Child,
    port: u16,
}

impl Listener {
    /// Listens in `cwd`, on `port`, or on any free port when it is 0.
    fn start(cwd: &Path, port: u16) -> Self {
        let script = format!(
            "import socket, time\n\
             s = socket.socket()\n\
             s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\n\
             s.bind(('127.0.0.1', {port}))\n\
             s.listen(8)\n\
             print(s.getsockname()[1], flush=True)\n\
             time.sleep(120)\n"
        );
        let mut child = Command::new("python3")
            .args(["-c", &script])
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut line = String::new();
        std::io::BufReader::new(stdout)
            .read_line(&mut line)
            .unwrap();
        let port = line
            .trim()
            .parse()
            .unwrap_or_else(|e| panic!("listener printed {line:?}: {e}"));
        Self { child, port }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_listening_process_in_a_graft_is_named_with_its_graft() {
    let s = Setup::new();
    s.run(&["new", "web"]).success();
    let listener = Listener::start(&s.path("web"), 0);
    let port = listener.port.to_string();

    let listing =
        String::from_utf8(s.run(&["ports"]).success().get_output().stdout.clone()).unwrap();
    assert!(listing.contains(&port), "{listing}");
    assert!(listing.contains("web"), "{listing}");
    // /proc gives the command line; macOS `lsof` gives the kernel's name for
    // it, `Python`.
    assert!(listing.to_lowercase().contains("python"), "{listing}");

    let out = s.run(&["ports", "--json"]).success();
    let json: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    let web = json["grafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "web")
        .expect("web in --json");
    assert_eq!(web["ports"].as_array().unwrap().len(), 1, "{json}");
    assert_eq!(
        web["ports"][0]["port"].as_u64(),
        Some(u64::from(listener.port))
    );
    assert_eq!(
        web["ports"][0]["pid"].as_u64(),
        Some(u64::from(listener.pid()))
    );
    assert!(
        json["outside"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["port"].as_u64() != Some(u64::from(listener.port))),
        "a graft's port is not outside every graft: {json}"
    );
    let reading = if cfg!(target_os = "macos") {
        "lsof"
    } else {
        "proc"
    };
    assert_eq!(json["scanner"].as_str(), Some(reading));
}

#[test]
fn a_process_outside_every_graft_is_listed_as_outside() {
    let s = Setup::new();
    s.run(&["new", "web"]).success();
    let elsewhere = tempfile::tempdir().unwrap();
    let listener = Listener::start(elsewhere.path(), 0);

    let out = s.run(&["ports", "--json"]).success();
    let json: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    let outside = json["outside"].as_array().unwrap();
    assert!(
        outside
            .iter()
            .any(|o| o["port"].as_u64() == Some(u64::from(listener.port))),
        "{json}"
    );
    for graft in json["grafts"].as_array().unwrap() {
        assert!(
            graft["ports"].as_array().unwrap().is_empty(),
            "{} claims a port: {json}",
            graft["name"]
        );
    }
    // Every graft is named, even one with nothing listening.
    assert!(
        json["grafts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "web")
    );
}

#[test]
fn free_names_a_port_nothing_holds_and_skips_one_that_is_bound() {
    let s = Setup::new();
    s.run(&["new", "web"]).success();
    let first = s.free(5173);
    assert!(first >= 5173);

    // A process outside every graft holds it: --free must move on.
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = Listener::start(elsewhere.path(), first);
    assert_eq!(outside.port, first);
    let second = s.free(first);
    assert_ne!(second, first);
    assert!(second > first);
    drop(outside);

    // A graft's own dev server holds a port: --free skips that too.
    let inside = Listener::start(&s.path("web"), 0);
    assert_ne!(s.free(inside.port), inside.port);
}

/// `PORT="$(graft ports --free)"` only works if stdout holds the number and
/// nothing else.
#[test]
fn free_prints_the_port_and_the_caveat_apart() {
    let s = Setup::new();
    let out = s.run(&["ports", "--free"]).success();
    let stdout = String::from_utf8(out.get_output().stdout.clone()).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout:?}");
    stdout.trim().parse::<u16>().unwrap();

    let out = s.run(&["ports", "--free", "--json"]).success();
    let json: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert!(json["port"].as_u64().unwrap() >= 5173);
}

/// A reading that cannot look must not be read as "no port is held".
#[test]
fn ports_says_nothing_was_checked_when_it_cannot_read_the_process_table() {
    let s = Setup::new();
    let blind = |args: &[&str]| {
        let mut c = graft(s.home.path());
        c.args(args)
            .current_dir(s.repo.path())
            .env("GRAFT_INUSE_SCANNER", "off")
            .assert()
    };
    blind(&["ports"])
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("ports were not checked"))
        .stderr(predicate::str::contains("Nothing was read"));
    blind(&["ports", "--free"])
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("ports were not checked"));
}
