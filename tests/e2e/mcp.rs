//! `graft mcp` (AGENTS.md Phase 15, ADR 0019), driven by a minimal MCP
//! client over stdio: JSON-RPC lines, no SDK, so the test sees exactly
//! what any client would.

// The helpers take `json!` values by value: call sites read as requests.
#![allow(clippy::needless_pass_by_value)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{git, git_repo};

struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Value>,
    next: u64,
    /// Notifications seen so far.
    notes: Vec<Value>,
}

#[test]
fn integrate_preserves_history_or_explicitly_squashes_over_mcp() {
    for squash in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        let r = repo.path();
        git(r, &["config", "user.name", "Graft Test"]);
        git(r, &["config", "user.email", "test@graft.invalid"]);
        git(r, &["branch", "land"]);
        let mut c = Client::start(home.path(), r);
        c.ok("graft_init", json!({}));
        c.ok(
            "graft_new",
            json!({"name": "history", "backend": "reflink"}),
        );
        for n in 1..=2 {
            c.ok("graft_run", json!({"name": "history", "command": ["sh", "-c", format!("echo {n} > file{n} && git add -A && git commit -qm 'feat: step {n}' --author='Author {n} <a{n}@example.com>'")]}));
        }
        let landed: Value = serde_json::from_str(&c.ok(
            "graft_integrate",
            json!({"names": ["history"], "onto": "land", "confirm": true, "squash": squash}),
        ))
        .unwrap();
        let commits = landed["results"][0]["commits"].as_array().unwrap();
        assert_eq!(commits.len(), if squash { 1 } else { 2 });
        assert_eq!(landed["results"][0]["commit"], *commits.last().unwrap());
        for commit in commits {
            let result = Command::new("git")
                .args(["merge-base", commit.as_str().unwrap(), "land"])
                .current_dir(r)
                .output()
                .unwrap();
            assert!(result.status.success());
            assert_eq!(
                String::from_utf8(result.stdout).unwrap().trim(),
                commit.as_str().unwrap()
            );
        }
    }
}

impl Client {
    fn start(home: &std::path::Path, root: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_graft"))
            .arg("mcp")
            .current_dir(root)
            .env("GRAFT_HOME", home)
            .env_remove("GRAFT_FS")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let mut c = Self {
            child,
            stdin,
            lines: rx,
            next: 1,
            notes: Vec::new(),
        };
        let init = c.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "graft-e2e", "version": "1"}
            }),
        );
        assert_eq!(init["serverInfo"]["name"], "graft", "{init}");
        // The instructions say which Root and version this server is.
        let instructions = init["instructions"].as_str().unwrap();
        let real = root.canonicalize().unwrap();
        assert!(
            instructions.contains(&format!("the Root at {}", real.display()))
                || instructions.contains(&format!("the Root at {}", root.display())),
            "{instructions}"
        );
        assert!(
            instructions.contains(&format!("(graft {})", env!("CARGO_PKG_VERSION"))),
            "{instructions}"
        );
        assert_eq!(
            init["capabilities"]["resources"]["subscribe"], true,
            "{init}"
        );
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }

    fn send(&mut self, v: &Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// Sends a request and waits for its response, keeping notifications.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let v = self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("no response to {method}"));
            if v.get("id") == Some(&json!(id)) {
                assert!(v.get("error").is_none(), "{method}: {v}");
                return v["result"].clone();
            }
            if v.get("method").is_some() {
                self.notes.push(v);
            }
        }
    }

    /// Calls a tool: its text and whether it is an error.
    fn call(&mut self, tool: &str, args: Value) -> (String, bool) {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}));
        let text = r["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        (text, r["isError"] == true)
    }

    fn ok(&mut self, tool: &str, args: Value) -> String {
        let (text, err) = self.call(tool, args.clone());
        assert!(!err, "{tool} {args}: {text}");
        text
    }

    /// Waits for a notification matching `pred`.
    fn wait_note(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(n) = self.notes.iter().find(|n| pred(n)) {
            return n.clone();
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let v = self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("no matching notification in 30 s"));
            if pred(&v) {
                return v;
            }
            if v.get("method").is_some() {
                self.notes.push(v);
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const LIB: &str = "def f():\n    return 1\n\n\ndef g():\n    return 2\n";

/// AGENTS.md Phase 15: an MCP client can run the full cycle: plan → new →
/// run → radar → integrate → prune, and destructive tools refuse without
/// confirmation.
#[test]
#[allow(clippy::too_many_lines)] // one scenario, step by step
fn an_agent_runs_the_whole_cycle_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    std::fs::write(r.join("lib.py"), LIB).unwrap();
    git(r, &["add", "lib.py"]);
    git(r, &["commit", "-qm", "lib"]);
    git(r, &["branch", "land"]);
    let mut c = Client::start(home.path(), r);

    // before init: the listing answers with the Roots registered on the
    // machine (none yet) and says how to register one; a tool that needs a
    // Root refuses, with the code and the step.
    let listing: Value = serde_json::from_str(&c.ok("graft_list", json!({}))).unwrap();
    assert_eq!(listing["roots"], json!([]), "{listing}");
    assert!(
        listing["warnings"]
            .to_string()
            .contains("call graft_init to register it as a Root; its files stay where they are"),
        "{listing}"
    );
    let e = error_of(&mut c, "graft_status", json!({}));
    assert_eq!(e["code"], "not_registered", "{e}");
    assert_eq!(
        e["hint"], "call graft_init to register it as a Root; its files stay where they are",
        "{e}"
    );
    let init: Value = serde_json::from_str(&c.ok("graft_init", json!({}))).unwrap();
    assert_eq!(init["registered"], true, "{init}");
    assert!(init["filesystem"].is_object(), "{init}");
    assert!(init["blueprint"].is_object(), "{init}");
    assert!(init["radar"].is_object(), "{init}");
    let again: Value = serde_json::from_str(&c.ok("graft_init", json!({}))).unwrap();
    assert_eq!(again["registered"], false, "{again}");
    assert_eq!(again["root"], init["root"]);

    let tools = c.request("tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "graft_init",
            "graft_new",
            "graft_list",
            "graft_path",
            "graft_doctor",
            "graft_fsck",
            "graft_stats",
            "graft_ports",
            "graft_telemetry",
            "graft_status",
            "graft_diff",
            "graft_ref",
            "graft_compare",
            "graft_run",
            "graft_bud",
            "graft_ring",
            "graft_rewind",
            "graft_radar",
            "graft_materialize",
            "graft_adopt",
            "graft_reopen",
            "graft_integrate",
            "graft_land",
            "graft_plan",
            "graft_prune",
            "graft_forget",
            "graft_root",
            "graft_env",
            "graft_log",
            "graft_claim",
            "graft_claims",
            "graft_queue",
            "graft_rebase",
            "graft_import",
            "graft_trust",
            "graft_gc"
        ]
    );

    // plan
    let plan: Value =
        serde_json::from_str(&c.ok("graft_plan", json!({"task": "Change `lib.py`."}))).unwrap();
    assert_eq!(plan["nodes"][0]["claims"][0]["path"], "lib.py", "{plan}");

    // new, run
    for g in ["a", "b"] {
        let made: Value =
            serde_json::from_str(&c.ok("graft_new", json!({"name": g, "backend": "reflink"})))
                .unwrap();
        assert_eq!(made["name"], g, "{made}");
        assert!(
            made["path"]
                .as_str()
                .unwrap()
                .ends_with(&format!("/mounts/{g}")),
            "{made}"
        );
    }
    for (g, v) in [("a", "10"), ("b", "11")] {
        c.ok(
            "graft_run",
            json!({"name": g, "command": ["sh", "-c", format!("sed -i.bak 's/return 1$/return {v}/' lib.py && rm lib.py.bak")]}),
        );
    }
    assert!(
        c.ok("graft_diff", json!({"name": "a"}))
            .contains("+    return 10")
    );
    assert!(
        c.ok("graft_diff", json!({"name": "a", "stat": true}))
            .contains(" lib.py | 2 +-\n 1 file changed, 1 insertion(+), 1 deletion(-)\n")
    );
    // graft_run cannot write outside the graft.
    let escape = r.join("escaped.txt");
    let (_, err) = c.call(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", format!("echo x > '{}'", escape.display())]}),
    );
    assert!(err && !escape.exists(), "graft_run wrote outside its graft");

    // radar: as a tool, as a resource, and as a subscription.
    let radar: Value = serde_json::from_str(&c.ok("graft_radar", json!({"graft": "a"}))).unwrap();
    assert_eq!(radar["overlaps"][0]["level"], "symbol", "{radar}");
    assert_eq!(radar["overlaps"][0]["symbols"], json!(["f"]));
    assert!(radar["second_roots"].is_array(), "{radar}");
    let forecast: Value = serde_json::from_str(&c.ok(
        "graft_radar",
        json!({"forecast": true, "names": ["a", "b"]}),
    ))
    .unwrap();
    assert!(forecast.get("conflicts").is_some(), "{forecast}");
    let listing: Value = serde_json::from_str(&c.ok("graft_list", json!({}))).unwrap();
    let first = &listing["grafts"][0];
    assert!(first.get("branch").is_some(), "{listing}");
    assert!(first.get("last_used_at").is_some(), "{listing}");
    assert!(first.get("saved_bytes").is_some(), "{listing}");
    assert!(first.get("saved_percent").is_some(), "{listing}");
    let doctor: Value = serde_json::from_str(&c.ok("graft_doctor", json!({}))).unwrap();
    assert!(doctor.get("space").is_some(), "{doctor}");
    let read = c.request("resources/read", json!({"uri": "graft://radar/a"}));
    assert!(
        read["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"symbol\""),
        "{read}"
    );
    c.request("resources/subscribe", json!({"uri": "graft://radar/a"}));
    let note = c.wait_note(|n| n["method"] == "notifications/resources/updated");
    assert_eq!(note["params"]["uri"], "graft://radar/a", "{note}");

    // integrate: refused without confirmation, then lands.
    let (text, err) = c.call("graft_integrate", json!({"names": ["a"], "onto": "land"}));
    assert!(err && text.contains("confirm: true"), "{text}");
    let before = Command::new("git")
        .args(["rev-parse", "land"])
        .current_dir(r)
        .output()
        .unwrap()
        .stdout;
    assert!(
        c.ok(
            "graft_integrate",
            json!({"names": ["a"], "onto": "land", "dry_run": true})
        )
        .contains("checked")
    );
    let after = Command::new("git")
        .args(["rev-parse", "land"])
        .current_dir(r)
        .output()
        .unwrap()
        .stdout;
    assert_eq!(before, after, "a dry run moved land");
    assert!(
        c.ok(
            "graft_integrate",
            json!({"names": ["a"], "onto": "land", "confirm": true})
        )
        .contains("landed")
    );
    let landed = Command::new("git")
        .args(["show", "land:lib.py"])
        .current_dir(r)
        .output()
        .unwrap()
        .stdout;
    assert!(String::from_utf8_lossy(&landed).contains("return 10"));

    // prune: b has unintegrated work, so force needs confirmation.
    let (text, _) = c.call("graft_prune", json!({"name": "b", "dry_run": true}));
    let dry: Value = serde_json::from_str(&text).unwrap();
    let output: Value = serde_json::from_str(dry["output"].as_str().unwrap()).unwrap();
    assert!(output.get("freed_bytes").is_some(), "{output}");
    assert!(output.get("shared_bytes").is_some(), "{output}");
    let (text, err) = c.call("graft_prune", json!({"name": "b"}));
    assert!(
        err && text.contains("work that pruning would lose"),
        "{text}"
    );
    let (text, err) = c.call("graft_prune", json!({"name": "b", "force": true}));
    assert!(err && text.contains("confirm: true"), "{text}");
    c.ok(
        "graft_prune",
        json!({"name": "b", "force": true, "confirm": true}),
    );
    c.ok("graft_prune", json!({"name": "a"}));
    let left: Value = serde_json::from_str(&c.ok("graft_list", json!({}))).unwrap();
    assert_eq!(left["grafts"], json!([]), "grafts left behind");
}

#[test]
fn claim_scope_and_queue_cross_the_mcp_wire() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    git(r, &["branch", "review"]);
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "auth", "backend": "reflink"}));

    let root: Value = serde_json::from_str(&c.ok("graft_root", json!({}))).unwrap();
    assert!(root["registered"].is_string(), "{root}");
    assert!(root["grafts"].as_u64().unwrap() >= 1, "{root}");

    let claimed: Value =
        serde_json::from_str(&c.ok("graft_claim", json!({"name": "auth", "claims": ["src/"]})))
            .unwrap();
    assert_eq!(claimed["claims"][0]["scope"], "prefix", "{claimed}");
    assert_eq!(claimed["claimed"], 1, "{claimed}");

    let claims: Value = serde_json::from_str(&c.ok("graft_claims", json!({}))).unwrap();
    assert!(
        claims["claims"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["graft"] == "auth" && c["scope"] == "prefix" && c["path"] == "src"),
        "{claims}"
    );

    c.ok(
        "graft_run",
        json!({"name": "auth", "command": ["sh", "-c", "echo x > file.txt"]}),
    );
    c.ok(
        "graft_integrate",
        json!({"names": ["auth"], "onto": "review", "dry_run": true}),
    );
    let queue: Value = serde_json::from_str(&c.ok("graft_queue", json!({}))).unwrap();
    let request = queue["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["graft"] == "auth")
        .unwrap_or_else(|| panic!("no request for auth in {queue}"));
    assert_eq!(request["state"], "checked", "{queue}");
    assert_eq!(request["dry_run"], true, "{queue}");
    assert!(
        request["output"].as_str().unwrap().contains("would land"),
        "{queue}"
    );

    let log: Value = serde_json::from_str(&c.ok("graft_log", json!({"name": "auth"}))).unwrap();
    assert!(log["entries"].is_array(), "{log}");
    let env: Value = serde_json::from_str(&c.ok("graft_env", json!({"name": "auth"}))).unwrap();
    assert_eq!(env["variables"], json!([]), "{env}");
    let gc: Value = serde_json::from_str(&c.ok("graft_gc", json!({"dry_run": true}))).unwrap();
    assert_eq!(gc["dry_run"], true, "{gc}");
    let (text, err) = c.call("graft_queue", json!({"prune": true}));
    assert!(err && text.contains("confirm: true"), "{text}");
    let (text, err) = c.call("graft_trust", json!({}));
    assert!(err && text.contains("confirm: true"), "{text}");
}

#[test]
fn new_tools_work_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    for g in ["a", "b"] {
        c.ok("graft_new", json!({"name": g, "backend": "reflink"}));
    }
    c.ok("graft_claim", json!({"name": "a", "claims": ["lib.py"]}));
    let (text, err) = c.call("graft_claim", json!({"name": "b", "claims": ["lib.py"]}));
    assert!(err, "claim conflict was not an error: {text}");
    let refused: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(refused["code"], "claim_refused", "{refused}");
    assert!(
        refused["hint"].as_str().unwrap().contains("graft_claims"),
        "{refused}"
    );

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.py"), "def f():\n    return 3\n").unwrap();
    let imported: Value = serde_json::from_str(&c.ok(
        "graft_import",
        json!({"name": "a", "dir": dir.path().to_str().unwrap()}),
    ))
    .unwrap();
    assert_eq!(imported["graft"], "a", "{imported}");
    assert!(imported["written"].as_u64().unwrap() >= 1, "{imported}");

    std::fs::write(r.join("new-in-root.txt"), "root moves on\n").unwrap();
    git(r, &["add", "new-in-root.txt"]);
    git(r, &["commit", "-qm", "root moved"]);
    let rebased: Value = serde_json::from_str(&c.ok("graft_rebase", json!({"name": "a"}))).unwrap();
    assert_eq!(rebased["graft"], "a", "{rebased}");
    assert_eq!(rebased["rebased"], true, "{rebased}");
    assert!(rebased["notes"].is_array(), "{rebased}");

    let trusted: Value =
        serde_json::from_str(&c.ok("graft_trust", json!({"confirm": true}))).unwrap();
    assert!(trusted["approved"].is_array(), "{trusted}");
    assert!(trusted["already_approved"].is_array(), "{trusted}");
    let gc: Value = serde_json::from_str(&c.ok("graft_gc", json!({"confirm": true}))).unwrap();
    assert_eq!(gc["dry_run"], false, "{gc}");
    assert!(gc["removed_layers"].is_number(), "{gc}");
}

#[test]
fn land_dry_run_reports_target_source_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "a", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo x > file.txt"]}),
    );
    let landed: Value = serde_json::from_str(&c.ok(
        "graft_land",
        json!({"names": ["a"], "dry_run": true, "no_push": true}),
    ))
    .unwrap();
    assert!(
        landed["target_source"].is_string(),
        "graft_land dropped target_source: {landed}"
    );
}

#[test]
fn bad_calls_are_tool_errors() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let init = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("init")
        .current_dir(repo.path())
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(init.success());
    let mut c = Client::start(home.path(), repo.path());
    for (tool, args, needle) in [
        (
            "graft_new",
            json!({"name": "--force"}),
            "must not start with '-'",
        ),
        (
            "graft_run",
            json!({"name": "x", "command": "rm -rf /"}),
            "array of strings",
        ),
        ("graft_shell", json!({}), "no tool graft_shell"),
        (
            "graft_diff",
            json!({"name": "missing"}),
            "no graft named missing",
        ),
    ] {
        let (text, err) = c.call(tool, args);
        assert!(err && text.contains(needle), "{tool}: {text}");
    }
}

#[test]
fn root_can_be_given_explicitly() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let init = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("init")
        .current_dir(repo.path())
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(init.success());
    let elsewhere = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_graft"))
        .args(["mcp", "--root"])
        .arg(repo.path())
        .current_dir(elsewhere.path())
        .env("GRAFT_HOME", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}})
    )
    .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let _ = child.kill();
    let _ = child.wait();
    assert!(line.contains("\"serverInfo\""), "{line}");
}

#[test]
fn mcp_refuses_to_start_outside_a_git_repository() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("mcp")
        .current_dir(dir.path())
        .env("GRAFT_HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("graft"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The error object of a failed call (ADR 0025).
fn error_of(c: &mut Client, tool: &str, args: Value) -> Value {
    let (text, err) = c.call(tool, args);
    assert!(err, "{tool} succeeded: {text}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{tool}: not JSON ({e}): {text}"))
}

#[cfg(target_os = "macos")]
#[test]
fn graft_run_reports_sandbox_denials_on_exit_zero() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let escape = repo.path().canonicalize().unwrap().join("escape.txt");
    let mut c = Client::start(home.path(), repo.path());
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "a", "backend": "reflink"}));
    let done: Value = serde_json::from_str(&c.ok(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo x > \"$1\"; exit 0", "sh", escape]}),
    ))
    .unwrap();
    assert_eq!(done["exit_code"], 0, "{done}");
    assert_eq!(done["sandbox"]["confined"], true, "{done}");
    assert!(!escape.exists());
    if done["sandbox"]["denied"] == json!([]) {
        let (held, asked) = crate::run::logged_denial(&escape);
        let unknown = done["sandbox"]["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains(crate::run::LOG_UNKNOWN));
        assert!(
            !held || unknown,
            "the log holds this run's denial, but graft_run named none: {done}\n{asked}"
        );
        #[allow(clippy::print_stderr)]
        {
            eprintln!(
                "skipped: graft_run named no denial, and the log holds none for this run:\n{asked}"
            );
        }
        return;
    }
    assert_eq!(done["sandbox"]["denied"], json!([escape]), "{done}");
    assert!(
        done["sandbox"]["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("pass write: [PATH]")),
        "{done}"
    );
}

/// Failed calls carry a stable code and a hint that names MCP tools, not
/// CLI commands; list and status answer in JSON (ADR 0025).
#[test]
#[allow(clippy::too_many_lines)] // one check per code, read top to bottom
fn failures_have_codes_and_mcp_hints() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    let init = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("init")
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(init.success());
    let mut c = Client::start(home.path(), r);

    // Empty lists are JSON too.
    assert_eq!(
        serde_json::from_str::<Value>(&c.ok("graft_list", json!({}))).unwrap()["grafts"],
        json!([])
    );
    assert_eq!(
        serde_json::from_str::<Value>(&c.ok("graft_status", json!({}))).unwrap()["grafts"],
        json!([])
    );

    let e = error_of(&mut c, "graft_status", json!({"name": "nosuch"}));
    assert_eq!(e["code"], "not_found", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("no graft named nosuch"),
        "{e}"
    );
    // A Root with no grafts at all: the name is not a typo of one, so the
    // step is creation, named as the tool it is under MCP.
    assert_eq!(
        e["hint"], "this Root has no grafts yet: graft_new with name: \"nosuch\" creates one",
        "{e}"
    );
    assert!(!e.to_string().contains("graft ls"), "{e}");

    let e = error_of(&mut c, "graft_new", json!({"name": "Bad_Name"}));
    assert_eq!(e["code"], "invalid_name", "{e}");

    let e = error_of(&mut c, "graft_integrate", json!({"names": ["a"]}));
    assert_eq!(e["code"], "confirm_required", "{e}");
    let e = error_of(&mut c, "graft_list", json!({"all": true}));
    assert_eq!(e["code"], "invalid_arguments", "{e}");

    // A command that fails inside graft_run is `failed`, with its output.
    let made: Value =
        serde_json::from_str(&c.ok("graft_new", json!({"name": "a", "backend": "reflink"})))
            .unwrap();
    assert_eq!(made["backend"], "reflink", "{made}");
    assert_eq!(made["layers"], json!([]), "{made}");
    // A command's exit code and its two streams, apart.
    let e = error_of(
        &mut c,
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo out; echo err >&2; exit 3"]}),
    );
    assert_eq!(e["code"], "command_failed", "{e}");
    assert_eq!(e["exit_code"], 3, "{e}");
    assert_eq!(e["signal"], Value::Null, "{e}");
    assert_eq!(e["stdout"], "out\n", "{e}");
    assert_eq!(e["stderr"], "err", "{e}");
    assert_eq!(e["timed_out"], false, "{e}");
    assert!(e["duration_ms"].is_u64(), "{e}");
    let done: Value = serde_json::from_str(&c.ok(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo fine"]}),
    ))
    .unwrap();
    assert_eq!(done["exit_code"], 0, "{done}");
    assert_eq!(
        done["sandbox"],
        json!({"confined": true, "denied": [], "hint": null}),
        "{done}"
    );
    assert_eq!(
        e["sandbox"],
        json!({"confined": true, "denied": [], "hint": null}),
        "{e}"
    );
    assert_eq!(done["stdout"], "fine\n", "{done}");
    let killed = error_of(
        &mut c,
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "kill -9 $$"]}),
    );
    assert_eq!(killed["code"], "command_failed", "{killed}");
    assert_eq!(killed["exit_code"], Value::Null, "{killed}");
    assert_eq!(killed["signal"], 9, "{killed}");

    // list and status describe the graft.
    let listing: Value = serde_json::from_str(&c.ok("graft_list", json!({}))).unwrap();
    assert!(
        listing["root"]
            .as_str()
            .is_some_and(|p| Path::new(p) == r.canonicalize().unwrap() || Path::new(p) == r),
        "{listing}"
    );
    assert_eq!(listing["version"], env!("CARGO_PKG_VERSION"), "{listing}");
    let list = &listing["grafts"];
    assert_eq!(list[0]["name"], "a", "{list}");
    assert_eq!(list[0]["backend"], "reflink", "{list}");
    assert_eq!(list[0]["changed"], 0, "{list}");
    // Disk use is opt-in: walking a large build tree takes seconds.
    assert!(list[0]["disk_bytes"].is_null(), "{list}");
    assert_eq!(list[0]["note"], "disk not measured", "{list}");
    let measured: Value = serde_json::from_str(&c.ok("graft_list", json!({"disk": true}))).unwrap();
    assert!(measured["grafts"][0]["disk_bytes"].is_u64(), "{measured}");
    assert!(measured["grafts"][0]["note"].is_null(), "{measured}");
    assert!(
        list[0]["path"].as_str().unwrap().ends_with("/mounts/a"),
        "{list}"
    );
    c.ok(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo hi > new.txt"]}),
    );
    let status: Value = serde_json::from_str(&c.ok("graft_status", json!({"name": "a"}))).unwrap();
    assert_eq!(
        status["grafts"][0]["changes"],
        json!([{"kind": "A", "path": "new.txt"}]),
        "{status}"
    );

    // Reflink grafts cannot be budded; the hint says how (ADR 0013).
    let e = error_of(&mut c, "graft_bud", json!({"src": "a", "dst": "b"}));
    assert_eq!(e["code"], "backend_unsupported", "{e}");
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("graft_new with backend"),
        "{e}"
    );
    // They can be ringed and rewound (ADR 0038).
    let ring: Value = serde_json::from_str(&c.ok("graft_ring", json!({"name": "a"}))).unwrap();
    assert_eq!(ring["label"], "ring-1", "{ring}");
    let e = error_of(&mut c, "graft_rewind", json!({"name": "a", "ring": "nope"}));
    assert_eq!(e["code"], "not_found", "{e}");
    c.ok(
        "graft_prune",
        json!({"name": "a", "force": true, "confirm": true}),
    );

    // A failing layer build: nothing created, the output and a next step.
    std::fs::write(
        r.join("graft.toml"),
        "[[layer]]\npath = \"deps\"\ninputs = [\"deps.lock\"]\nbuild = 'echo resolving; echo broken toolchain >&2; exit 3'\n",
    )
    .unwrap();
    std::fs::write(r.join("deps.lock"), "v1\n").unwrap();
    git(r, &["add", "-A"]);
    git(r, &["add", "-f", "graft.toml"]);
    git(r, &["commit", "-qm", "layer"]);
    let trust = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("trust")
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(trust.success());
    let e = error_of(
        &mut c,
        "graft_new",
        json!({"name": "b", "backend": "reflink"}),
    );
    assert_eq!(e["code"], "layer_build_failed", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains("broken toolchain"),
        "{e}"
    );
    assert!(
        e["hint"].as_str().unwrap().contains("call graft_new again"),
        "{e}"
    );
    // It names the environment the build ran in: the MCP client's.
    let message = e["message"].as_str().unwrap();
    assert!(message.contains("build environment: `echo` is /"), "{e}");
    assert!(message.contains("PATH="), "{e}");
    // The hint is not repeated in the message.
    assert!(!message.contains("call graft_new again"), "{e}");
    assert_eq!(
        serde_json::from_str::<Value>(&c.ok("graft_list", json!({}))).unwrap()["grafts"],
        json!([])
    );
}

/// `graft_ring` then `graft_rewind` over MCP on a virtual graft, and the undo
/// hint names the tool (ADR 0025).
#[cfg(any(
    all(feature = "fuse-tests", target_os = "linux"),
    all(feature = "nfs-tests", target_os = "macos")
))]
#[test]
fn rings_rewind_over_mcp() {
    let (var, backend) = if cfg!(target_os = "linux") {
        ("GRAFT_TEST_FUSE", "fuse")
    } else {
        ("GRAFT_TEST_NFS", "nfs")
    };
    assert_eq!(std::env::var(var).as_deref(), Ok("1"), "needs {var}=1");
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    let init = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("init")
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(init.success());
    let mut c = Client::start(home.path(), r);
    c.ok("graft_new", json!({"name": "v", "backend": backend}));
    c.ok(
        "graft_run",
        json!({"name": "v", "command": ["sh", "-c", "echo one > a.txt"]}),
    );
    c.ok("graft_ring", json!({"name": "v", "label": "one"}));
    c.ok(
        "graft_run",
        json!({"name": "v", "command": ["sh", "-c", "echo two > b.txt"]}),
    );
    let done: Value =
        serde_json::from_str(&c.ok("graft_rewind", json!({"name": "v", "ring": "one"}))).unwrap();
    assert_eq!(done["ring"], "one", "{done}");
    assert!(
        done["undo"].as_str().unwrap().starts_with("undo-"),
        "{done}"
    );
    let status: Value = serde_json::from_str(&c.ok("graft_status", json!({"name": "v"}))).unwrap();
    assert_eq!(
        status["grafts"][0]["changes"],
        json!([{"kind": "A", "path": "a.txt"}]),
        "{status}"
    );
    let e = error_of(&mut c, "graft_rewind", json!({"name": "v", "ring": "nope"}));
    assert_eq!(e["code"], "not_found", "{e}");
    assert!(e["hint"].as_str().unwrap().contains("graft_ring"), "{e}");
    c.ok(
        "graft_prune",
        json!({"name": "v", "force": true, "confirm": true}),
    );
    let stop = Command::new(env!("CARGO_BIN_EXE_graft"))
        .args(["daemon", "stop"])
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(stop.success());
}

/// Integrate's and prune's refusals have their own codes and MCP wording;
/// a dry run predicts the checked-out-branch refusal; plan lists what it
/// could not place (ADR 0025).
#[test]
#[allow(clippy::too_many_lines)] // one scenario, step by step
fn refusals_have_codes_and_dry_runs_predict_them() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    std::fs::create_dir_all(r.join("pkg")).unwrap();
    std::fs::write(r.join("lib.py"), LIB).unwrap();
    std::fs::write(r.join("pkg/one.py"), "X = 1\n").unwrap();
    std::fs::write(r.join("pkg/two.py"), "Y = 2\n").unwrap();
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "lib"]);
    let init = Command::new(env!("CARGO_BIN_EXE_graft"))
        .arg("init")
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(init.success());
    let mut c = Client::start(home.path(), r);
    let head = |r: &Path| {
        String::from_utf8(
            Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(r)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
    };
    let before = head(r);

    // plan: a directory expands, a new file is reported, not dropped.
    let plan: Value = serde_json::from_str(&c.ok(
        "graft_plan",
        json!({"task": "Edit `pkg` and add `pkg/three.py`."}),
    ))
    .unwrap();
    let claimed: Vec<&str> = plan["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|n| n["claims"].as_array().unwrap())
        .map(|c| c["path"].as_str().unwrap())
        .collect();
    assert!(
        claimed.contains(&"pkg/one.py") && claimed.contains(&"pkg/two.py"),
        "{plan}"
    );
    assert_eq!(plan["unresolved"], json!(["pkg/three.py"]), "{plan}");

    c.ok("graft_new", json!({"name": "a", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "a", "command": ["sh", "-c", "echo 'Z = 3' >> pkg/one.py"]}),
    );
    // main is checked out in Root: the dry run already refuses, in MCP terms.
    let e = error_of(
        &mut c,
        "graft_integrate",
        json!({"names": ["a"], "onto": "main", "dry_run": true}),
    );
    assert_eq!(e["code"], "checkout_would_fall_behind", "{e}");
    let results: Value = serde_json::from_str(e["output"].as_str().unwrap()).unwrap();
    assert_eq!(
        results["results"][0]["code"], "checkout_would_fall_behind",
        "{results}"
    );
    let why = results["results"][0]["output"].as_str().unwrap();
    assert!(
        why.contains("update_checkout: true") && !why.contains("--update-checkout"),
        "{why}"
    );
    // With update_checkout the dry run passes, and so does the real one.
    let dry: Value = serde_json::from_str(&c.ok(
        "graft_integrate",
        json!({"names": ["a"], "onto": "main", "dry_run": true, "update_checkout": true}),
    ))
    .unwrap();
    assert_eq!(dry["results"][0]["state"], "checked", "{dry}");
    assert_eq!(head(r), before, "a dry run moved main");
    let landed: Value = serde_json::from_str(&c.ok(
        "graft_integrate",
        json!({"names": ["a"], "onto": "main", "update_checkout": true, "confirm": true}),
    ))
    .unwrap();
    assert_eq!(landed["results"][0]["state"], "landed", "{landed}");
    assert_eq!(landed["results"][0]["code"], "landed", "{landed}");
    assert_eq!(landed["gated"], false, "{landed}");
    let commit = landed["results"][0]["commit"].as_str().unwrap();
    assert_eq!(head(r).trim(), commit, "{landed}");

    // prune: would-lose-work has its own code and an MCP hint.
    c.ok("graft_new", json!({"name": "b", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "b", "command": ["sh", "-c", "echo w > work.txt"]}),
    );
    let e = error_of(&mut c, "graft_prune", json!({"name": "b"}));
    assert_eq!(e["code"], "work_would_be_lost", "{e}");
    let hint = e["hint"].as_str().unwrap();
    assert!(
        hint.contains("force: true and confirm: true") && !hint.contains("--force"),
        "{e}"
    );
    let pruned: Value = serde_json::from_str(&c.ok(
        "graft_prune",
        json!({"name": "b", "force": true, "confirm": true}),
    ))
    .unwrap();
    assert_eq!(pruned, json!({"name": "b", "pruned": true}));
    c.ok("graft_prune", json!({"name": "a"}));
}

/// An agent can diagnose the machine and hand the user a bug-report bundle.
#[test]
fn doctor_over_mcp_reports_and_writes_a_bundle() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    let v: Value = serde_json::from_str(&c.ok("graft_doctor", json!({}))).unwrap();
    assert_eq!(v["healthy"], true);
    assert!(v["reflink"].is_string(), "{v}");
    assert!(v.get("report").is_none());

    let v: Value = serde_json::from_str(&c.ok("graft_doctor", json!({"report": true}))).unwrap();
    let path = std::path::PathBuf::from(v["report"].as_str().unwrap());
    assert!(path.starts_with(home.path().join("reports")), "{path:?}");
    let b: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(b["doctor"]["healthy"], true);
}

/// A failed call names its request ID, to match against graftd's log.
#[test]
fn failures_carry_a_request_id() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    c.ok("graft_init", json!({}));
    let (text, err) = c.call("graft_path", json!({"name": "missing"}));
    assert!(err, "{text}");
    let v: Value = serde_json::from_str(&text).unwrap();
    let id = v["request_id"].as_str().unwrap_or_default();
    assert!(id.starts_with("mcp-"), "{v}");
    assert!(id.parse::<graft_core::RequestId>().is_ok(), "{id}");
}

/// An agent can check Root's stored state.
#[test]
fn fsck_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    c.ok("graft_init", json!({}));
    let v: Value = serde_json::from_str(&c.ok("graft_fsck", json!({}))).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["findings"], json!([]));
}

/// `graft_stats` says when there is no daemon to ask, instead of starting one.
#[test]
fn stats_over_mcp_without_a_daemon() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    let v: Value = serde_json::from_str(&c.ok("graft_stats", json!({}))).unwrap();
    assert_eq!(v, json!({"running": false}));
}

/// An agent can read and turn off telemetry, and turn it on only with
/// `confirm` (the user asked).
#[test]
fn telemetry_over_mcp_needs_confirmation_to_turn_on() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    let v: Value = serde_json::from_str(&c.ok("graft_telemetry", json!({}))).unwrap();
    assert_eq!(v["consent"], false, "{v}");
    let e = error_of(&mut c, "graft_telemetry", json!({"action": "on"}));
    assert_eq!(e["code"], "confirm_required", "{e}");
    assert!(!home.path().join("telemetry/consent").exists());
    let v: Value =
        serde_json::from_str(&c.ok("graft_telemetry", json!({"action": "on", "confirm": true})))
            .unwrap();
    assert_eq!(v["consent"], true, "{v}");
    assert!(v["collects"].as_str().unwrap().contains("Never arguments"));
    let v: Value =
        serde_json::from_str(&c.ok("graft_telemetry", json!({"action": "off"}))).unwrap();
    assert_eq!(v["consent"], false, "{v}");
}

/// A process working in the graft blocks the prune with its own code, and the
/// hint names the MCP argument rather than the CLI flag (GRAF-40).
#[test]
fn graft_prune_refuses_while_a_process_works_in_the_graft() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "busy"}));
    let out = Command::new(env!("CARGO_BIN_EXE_graft"))
        .args(["path", "busy"])
        .current_dir(repo.path())
        .env("GRAFT_HOME", home.path())
        .output()
        .unwrap();
    let path = std::path::PathBuf::from(String::from_utf8(out.stdout).unwrap().trim_end());
    let mut holder = Command::new("sh")
        .arg("-c")
        .arg("exec sleep 60")
        .current_dir(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));

    let e = error_of(&mut c, "graft_prune", json!({"name": "busy"}));
    assert_eq!(e["code"], "graft_in_use", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains(&format!("pid {}", holder.id())),
        "{e}"
    );
    let hint = e["hint"].as_str().unwrap();
    assert!(
        hint.contains("force: true and confirm: true") && !hint.contains("--force"),
        "{e}"
    );
    assert!(path.exists(), "a refused prune must not touch anything");

    let _ = holder.kill();
    let _ = holder.wait();
    c.ok("graft_prune", json!({"name": "busy"}));
}

/// `git` in `dir`, returning its trimmed stdout.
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
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

/// A Root with a bare `origin` its `main` tracks, as `graft land` needs.
fn root_with_origin() -> (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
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
    (home, repo, remote)
}

/// Another commit pushed to `origin/main` by someone else.
fn advance_remote(remote: &Path) {
    let other = tempfile::tempdir().unwrap();
    let url = remote.display().to_string();
    git(other.path(), &["clone", "-q", &url, "."]);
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

/// `graft_ports` lists what listens and names a free port.
#[test]
fn ports_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let mut c = Client::start(home.path(), repo.path());
    c.ok("graft_init", json!({}));
    let listed: Value = serde_json::from_str(&c.ok("graft_ports", json!({}))).unwrap();
    assert!(listed["scanner"].is_string(), "{listed}");
    assert!(listed["listening"].is_u64(), "{listed}");
    assert_eq!(listed["grafts"], json!([]), "{listed}");

    let free: Value =
        serde_json::from_str(&c.ok("graft_ports", json!({"free": true, "from": 60000}))).unwrap();
    assert!(free["port"].as_u64().unwrap() >= 60000, "{free}");
    assert_eq!(free["from"], 60000);

    // from says where free starts, so it is refused without free.
    let e = error_of(&mut c, "graft_ports", json!({"from": 3000}));
    assert_eq!(e["code"], "invalid_arguments", "{e}");
    assert!(e["message"].as_str().unwrap().contains("free: true"), "{e}");
}

/// `graft_materialize` writes a branch and a directory, commits nothing
/// twice, and needs `confirm` to push.
#[test]
fn materialize_over_mcp() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "ship", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "ship", "command": ["sh", "-c", "echo shipped > shipped.txt"]}),
    );

    // Pushing publishes a branch, so it needs the confirmation.
    let e = error_of(
        &mut c,
        "graft_materialize",
        json!({"name": "ship", "branch": "pr/ship", "push": "origin"}),
    );
    assert_eq!(e["code"], "confirm_required", "{e}");
    assert!(
        !git_out(r, &["branch", "--list", "pr/ship"]).contains("pr/ship"),
        "a refused materialize created the branch"
    );

    let made: Value = serde_json::from_str(&c.ok(
        "graft_materialize",
        json!({"name": "ship", "branch": "pr/ship", "message": "feat: ship it"}),
    ))
    .unwrap();
    assert_eq!(made["graft"], "ship", "{made}");
    assert_eq!(made["branch"], "pr/ship", "{made}");
    assert_eq!(made["up_to_date"], false, "{made}");
    let commit = made["commit"].as_str().unwrap();
    assert_eq!(git_out(r, &["rev-parse", "pr/ship"]), commit);
    assert_eq!(git_out(r, &["show", "pr/ship:shipped.txt"]), "shipped");
    assert_eq!(
        git_out(r, &["log", "-1", "--format=%s", "pr/ship"]),
        "feat: ship it"
    );

    // Appending when the branch has the files already commits nothing.
    let again: Value = serde_json::from_str(&c.ok(
        "graft_materialize",
        json!({"name": "ship", "branch": "pr/ship", "append": true}),
    ))
    .unwrap();
    assert_eq!(again["up_to_date"], true, "{again}");
    assert_eq!(git_out(r, &["rev-parse", "pr/ship"]), commit);

    // A plain directory, outside Root, for a tool that cannot use a graft.
    let dir = home.path().join("out");
    let written: Value = serde_json::from_str(&c.ok(
        "graft_materialize",
        json!({"name": "ship", "dir": dir.display().to_string()}),
    ))
    .unwrap();
    assert_eq!(written["dir"], dir.display().to_string(), "{written}");
    assert_eq!(
        std::fs::read_to_string(dir.join("shipped.txt")).unwrap(),
        "shipped\n"
    );

    // A dry run names the paths and writes neither objects nor a branch.
    let dry: Value = serde_json::from_str(&c.ok(
        "graft_materialize",
        json!({"name": "ship", "branch": "pr/dry", "dry_run": true}),
    ))
    .unwrap();
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["pushed"], false, "{dry}");
    assert_eq!(git_out(r, &["branch", "--list", "pr/dry"]), "");
}

/// `graft_land` integrates, commits and pushes; a dirty Root is refused
/// with its own code and an MCP hint, and nothing is pushed.
#[test]
fn land_over_mcp_refuses_a_dirty_root_then_pushes() {
    let (home, repo, remote) = root_with_origin();
    let r = repo.path();
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "grip", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "grip", "command": ["sh", "-c", "echo grip > grip.txt"]}),
    );
    let before = git_out(r, &["rev-parse", "HEAD"]);

    std::fs::write(r.join("README.md"), "dirty\n").unwrap();
    let e = error_of(
        &mut c,
        "graft_land",
        json!({"names": ["grip"], "confirm": true}),
    );
    assert_eq!(e["code"], "root_not_clean", "{e}");
    let hint = e["hint"].as_str().unwrap();
    assert!(hint.contains("allow_dirty: true"), "{e}");
    assert!(!hint.contains("--allow-dirty"), "{e}");
    assert!(
        e["output"].as_str().unwrap().contains("\"pushed\":false"),
        "{e}"
    );
    assert_eq!(git_out(r, &["rev-parse", "HEAD"]), before);
    assert_eq!(git_out(remote.path(), &["rev-parse", "main"]), before);

    // Without confirm it refuses before anything runs.
    git(r, &["checkout", "--", "README.md"]);
    let e = error_of(&mut c, "graft_land", json!({"names": ["grip"]}));
    assert_eq!(e["code"], "confirm_required", "{e}");

    let landed: Value =
        serde_json::from_str(&c.ok("graft_land", json!({"names": ["grip"], "confirm": true})))
            .unwrap();
    assert_eq!(landed["code"], "landed", "{landed}");
    assert_eq!(landed["branch"], "main", "{landed}");
    assert_eq!(landed["target_source"], "root_head", "{landed}");
    assert_eq!(landed["pushed"], true, "{landed}");
    let head = git_out(r, &["rev-parse", "HEAD"]);
    assert_eq!(landed["commit"], head, "{landed}");
    assert_eq!(git_out(remote.path(), &["rev-parse", "main"]), head);
    assert_eq!(git_out(r, &["show", "main:grip.txt"]), "grip");
}

/// A rejected push leaves the remote untouched: the commit stays in Root
/// and the call says why.
#[test]
fn land_over_mcp_pushes_nothing_when_the_push_is_rejected() {
    let (home, repo, remote) = root_with_origin();
    let r = repo.path();
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "late", "backend": "reflink"}));
    c.ok(
        "graft_run",
        json!({"name": "late", "command": ["sh", "-c", "echo late > late.txt"]}),
    );
    let base = git_out(r, &["rev-parse", "HEAD"]);
    advance_remote(remote.path());
    let theirs = git_out(remote.path(), &["rev-parse", "main"]);
    assert_ne!(theirs, base);

    let e = error_of(
        &mut c,
        "graft_land",
        json!({"names": ["late"], "confirm": true}),
    );
    assert_eq!(e["code"], "push_rejected", "{e}");
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("call graft_land again"),
        "{e}"
    );
    assert_eq!(
        git_out(remote.path(), &["rev-parse", "main"]),
        theirs,
        "a rejected push changed the remote"
    );
    assert!(
        e["output"].as_str().unwrap().contains("\"pushed\":false"),
        "{e}"
    );
    // The landing is committed in Root's checkout and safe, with nothing
    // else left uncommitted.
    assert_ne!(git_out(r, &["rev-parse", "main"]), base);
    assert_eq!(git_out(r, &["show", "HEAD:late.txt"]), "late");
    assert_eq!(crate::porcelain(r), "");
}

/// `graft_ref` serves a read-only baseline and `graft_compare` answers
/// whose a failure is; both need a virtual filesystem.
#[cfg(any(
    all(feature = "fuse-tests", target_os = "linux"),
    all(feature = "nfs-tests", target_os = "macos")
))]
#[test]
fn ref_and_compare_over_mcp() {
    let (var, backend) = if cfg!(target_os = "linux") {
        ("GRAFT_TEST_FUSE", "fuse")
    } else {
        ("GRAFT_TEST_NFS", "nfs")
    };
    assert_eq!(std::env::var(var).as_deref(), Ok("1"), "needs {var}=1");
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let r = repo.path();
    git(r, &["config", "user.name", "Graft Test"]);
    git(r, &["config", "user.email", "test@graft.invalid"]);
    std::fs::write(
        r.join("check.sh"),
        "#!/bin/sh\nif grep -q broken app.txt; then echo 'FAIL check.sh > app is broken'; exit 1; fi\necho ok\n",
    )
    .unwrap();
    std::fs::write(r.join("app.txt"), "ok\n").unwrap();
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "check"]);
    git(r, &["tag", "good"]);
    let mut c = Client::start(home.path(), r);
    c.ok("graft_init", json!({}));
    c.ok("graft_new", json!({"name": "t", "backend": backend}));
    c.ok(
        "graft_run",
        json!({"name": "t", "command": ["sh", "-c", "echo broken > app.txt"]}),
    );

    // The baseline: one ref graft per commit, read-only.
    let first: Value = serde_json::from_str(&c.ok("graft_ref", json!({"rev": "good"}))).unwrap();
    assert_eq!(first["ref"], "good", "{first}");
    assert_eq!(first["created"], true, "{first}");
    assert_eq!(first["read_only"], true, "{first}");
    let path = std::path::PathBuf::from(first["path"].as_str().unwrap());
    let second: Value = serde_json::from_str(&c.ok("graft_ref", json!({"rev": "good"}))).unwrap();
    assert_eq!(second["created"], false, "{second}");
    assert_eq!(second["name"], first["name"], "{second}");
    assert_eq!(second["path"], first["path"], "{second}");
    let refused = std::fs::write(path.join("app.txt"), "mine\n").unwrap_err();
    assert!(
        matches!(refused.raw_os_error(), Some(30 | 13)),
        "{refused:?}"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("app.txt")).unwrap(),
        "ok\n"
    );

    // Only the graft fails, and that verdict is a successful call.
    let cmp: Value = serde_json::from_str(&c.ok(
        "graft_compare",
        json!({"name": "t", "against": "good", "command": ["sh", "check.sh"]}),
    ))
    .unwrap();
    assert_eq!(cmp["verdict"], "yours", "{cmp}");
    assert_eq!(cmp["graft"]["exit_code"], 1, "{cmp}");
    assert_eq!(cmp["ref"]["exit_code"], 0, "{cmp}");
    assert_eq!(cmp["ref"]["read_only"], true, "{cmp}");
    assert_eq!(cmp["only_graft"].as_array().unwrap().len(), 1, "{cmp}");
    assert_eq!(cmp["only_ref"], json!([]), "{cmp}");
    assert!(
        cmp["normalised"].as_str().unwrap().contains("timing"),
        "{cmp}"
    );

    // A revision that does not resolve is refused by name, with its code.
    for (tool, args) in [
        (
            "graft_compare",
            json!({"name": "t", "against": "no-such-branch", "command": ["true"]}),
        ),
        ("graft_ref", json!({"rev": "no-such-branch"})),
    ] {
        let e = error_of(&mut c, tool, args);
        assert_eq!(e["code"], "bad_revision", "{tool}: {e}");
        assert!(
            e["message"].as_str().unwrap().contains("no-such-branch"),
            "{e}"
        );
    }

    c.ok(
        "graft_prune",
        json!({"name": "t", "force": true, "confirm": true}),
    );
    let stop = Command::new(env!("CARGO_BIN_EXE_graft"))
        .args(["daemon", "stop"])
        .current_dir(r)
        .env("GRAFT_HOME", home.path())
        .status()
        .unwrap();
    assert!(stop.success());
}
