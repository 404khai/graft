//! `graft radar`: overlapping work across live grafts (AGENTS.md Phase 12,
//! ADR 0016), on reflink grafts (the default backend).

// Timings belong in CI logs.
#![allow(clippy::print_stderr)]

use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{git, git_repo, graft};

const LIB: &str = "pub fn one() -> u32 {\n    1\n}\n\npub fn two() -> u32 {\n    2\n}\n\npub fn three() -> u32 {\n    3\n}\n";

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        for (p, c) in files {
            std::fs::write(repo.path().join(p), c).unwrap();
        }
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-qm", "fixture"]);
        let f = Self { home, repo };
        f.ok(&["init"]);
        f
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.current_dir(self.repo.path()).env_remove("GRAFT_FS");
        c
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "graft {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn new_graft(&self, name: &str) -> PathBuf {
        self.ok(&["new", name, "--backend", "reflink"]);
        PathBuf::from(self.ok(&["path", name]).trim())
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        let mut a = vec!["radar", "--json"];
        a.extend_from_slice(args);
        serde_json::from_str(&self.ok(&a)).unwrap()
    }
}

fn edit(dir: &Path, file: &str, from: &str, to: &str) {
    let p = dir.join(file);
    let s = std::fs::read_to_string(&p).unwrap();
    assert!(s.contains(from), "{from:?} not in {}", p.display());
    std::fs::write(&p, s.replacen(from, to, 1)).unwrap();
}

fn levels(v: &serde_json::Value) -> Vec<(String, String, String)> {
    v["overlaps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["level"].as_str().unwrap().to_owned(),
                format!(
                    "{}+{}",
                    o["grafts"][0].as_str().unwrap(),
                    o["grafts"][1].as_str().unwrap()
                ),
                o["symbols"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap())
                    .collect::<Vec<_>>()
                    .join(","),
            )
        })
        .collect()
}

#[test]
fn same_function_is_symbol_level_and_different_functions_path_level() {
    let f = Fixture::new(&[("lib.rs", LIB), ("README.md", "hello\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    let c = f.new_graft("c");
    let early = f.ok(&["radar"]);
    assert!(
        early.starts_with("No overlaps between live grafts.\n"),
        "{early}"
    );
    assert_eq!(early.matches("nothing changed").count(), 3, "{early}");
    edit(&a, "lib.rs", "    1\n", "    10\n");
    edit(&b, "lib.rs", "    1\n", "    11\n");
    edit(&c, "lib.rs", "    3\n", "    30\n");
    std::fs::write(c.join("README.md"), "changed\n").unwrap();
    let found = levels(&f.json(&[]));
    assert_eq!(
        found,
        [
            ("symbol".to_owned(), "a+b".to_owned(), "one".to_owned()),
            ("path".to_owned(), "a+c".to_owned(), String::new()),
            ("path".to_owned(), "b+c".to_owned(), String::new()),
        ]
    );
    let table = f.ok(&["radar"]);
    assert!(table.starts_with("LEVEL"), "{table}");
    let work: Vec<&str> = table
        .lines()
        .skip_while(|l| !l.starts_with("GRAFT  "))
        .skip(1)
        .take(3)
        .collect();
    assert_eq!(work.len(), 3, "one row per live graft: {table}");
    assert!(
        work[0].starts_with("a ") && work[0].contains("lib.rs"),
        "{table}"
    );
    assert!(
        work[1].starts_with("b ") && work[1].contains("lib.rs"),
        "{table}"
    );
    assert!(
        work[2].starts_with("c ") && work[2].contains("README.md"),
        "{table}"
    );
    assert!(
        table.contains("note: behaviour checks are off: graft.toml has no [radar] test"),
        "{table}"
    );
}

/// Radar says what each live graft would touch, not only whether two of
/// them overlap: a path list with a count, bounded in the text report and
/// listed in full with `--paths`. The overlap verdict and the JSON keys
/// radar already had are unchanged (GRAF-26, ADR 0057).
#[test]
fn work_lists_what_each_live_graft_touches() {
    let files: Vec<(&str, &str)> = std::iter::once(("lib.rs", LIB))
        .chain([
            ("f1.txt", "1\n"),
            ("f2.txt", "2\n"),
            ("f3.txt", "3\n"),
            ("f4.txt", "4\n"),
            ("f5.txt", "5\n"),
            ("f6.txt", "6\n"),
            ("f7.txt", "7\n"),
        ])
        .collect();
    let f = Fixture::new(&files);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    assert!(
        f.ok(&["radar"]).contains("nothing changed"),
        "an untouched graft says so"
    );
    for n in 1..=7 {
        std::fs::write(a.join(format!("f{n}.txt")), format!("{n} edited\n")).unwrap();
    }
    edit(&a, "lib.rs", "    1\n", "    10\n");
    edit(&b, "lib.rs", "    2\n", "    20\n");

    // The verdict is unchanged, and now says what each graft would land.
    let table = f.ok(&["radar"]);
    assert!(table.contains("a + b"), "{table}");
    assert!(table.contains("TOUCHES"), "{table}");
    let rows: Vec<&str> = table
        .lines()
        .skip_while(|l| !l.starts_with("GRAFT  "))
        .filter(|l| l.starts_with("a ") || l.starts_with("b "))
        .collect();
    assert_eq!(rows.len(), 2, "one row per live graft: {table}");
    assert!(rows[0].starts_with("a "), "{table}");
    assert!(rows[0].contains('8'), "a changed eight paths: {table}");
    assert!(
        rows[0].contains("(+3 more; `graft radar --paths` lists every path)"),
        "five paths, then a count of the rest: {table}"
    );
    assert!(!rows[0].contains("f7.txt"), "the list is bounded: {table}");
    assert!(
        rows[1].starts_with("b ") && rows[1].contains("lib.rs"),
        "{table}"
    );

    // --paths lists every path, `--verbose` too.
    for flag in ["--paths", "--verbose"] {
        let all = f.ok(&["radar", flag]);
        assert!(all.contains("f6.txt") && all.contains("f7.txt"), "{all}");
        assert!(!all.contains(" more"), "{all}");
    }

    // JSON keeps its shape and carries every path.
    let v = f.json(&[]);
    assert_eq!(
        levels(&v),
        [("path".to_owned(), "a+b".to_owned(), String::new())]
    );
    let work = v["work"].as_array().unwrap();
    assert_eq!(work.len(), 2, "{v}");
    assert_eq!(work[0]["name"], "a");
    assert_eq!(work[0]["changed"], 8);
    let paths: Vec<&str> = work[0]["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "f1.txt", "f2.txt", "f3.txt", "f4.txt", "f5.txt", "f6.txt", "f7.txt", "lib.rs"
        ]
    );
    assert_eq!(work[1]["name"], "b");
    assert_eq!(work[1]["changed"], 1);
}

/// AGENTS.md Phase 12 target: a same-function overlap is reported at
/// symbol level within 5 s of the second write, by `graft radar --watch`.
#[test]
fn watch_reports_a_symbol_overlap_within_five_seconds() {
    let f = Fixture::new(&[("lib.rs", LIB)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "lib.rs", "    2\n", "    20\n");
    let mut watch = Command::new(env!("CARGO_BIN_EXE_graft"))
        .current_dir(f.repo.path())
        .env("GRAFT_HOME", f.home.path())
        .env_remove("GRAFT_FS")
        .args(["radar", "--watch", "--json", "--interval", "1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = watch.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send((Instant::now(), line)).is_err() {
                break;
            }
        }
    });
    // Let the watcher take its first scan, then make the second write.
    std::thread::sleep(Duration::from_millis(1500));
    let written = Instant::now();
    edit(&b, "lib.rs", "    2\n", "    21\n");
    let seen = loop {
        let (at, line) = rx
            .recv_timeout(Duration::from_secs(30))
            .expect("no overlap reported in 30 s");
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        if v["event"] == "added" && v["overlap"]["level"] == "symbol" {
            assert_eq!(v["overlap"]["symbols"], serde_json::json!(["two"]));
            break at;
        }
    };
    let _ = watch.kill();
    let _ = watch.wait();
    let latency = seen.duration_since(written);
    eprintln!("radar --watch: symbol overlap reported {latency:?} after the second write");
    assert!(latency < Duration::from_secs(5), "took {latency:?}");
}

const PY: &str = "def one():\n    return 1\n\n\ndef two():\n    return 2\n";

const CALC: &str = "def rate():\n    return 2\n\n\ndef total(x):\n    return x * rate()\n\n\ndef tax(x):\n    return x // 10\n";
const RADAR_TOML: &str =
    "[radar]\ntest = \"for t in test_*.py; do python3 $t || exit 1; done\"\ntimeout_secs = 120\n";

/// AGENTS.md Phase 12: a seeded behavioural conflict (both pass alone,
/// fail together) is detected by a speculative merge.
#[test]
fn a_seeded_behavioural_conflict_is_detected() {
    let f = Fixture::new(&[
        ("calc.py", CALC),
        ("test_calc.py", "import calc\nassert calc.total(5) == 10\n"),
        ("graft.toml", RADAR_TOML),
    ]);
    let (_a, b) = seeded_pair(&f);

    // The command needs approval before it runs.
    let v = f.json(&["--check"]);
    assert_eq!(levels(&v)[0].0, "path");
    assert!(
        v["notes"][0].as_str().unwrap().contains("not approved"),
        "{v}"
    );
    f.ok(&["trust"]);

    let started = Instant::now();
    let v = f.json(&["--check"]);
    eprintln!(
        "radar --check with three speculative runs took {:?}",
        started.elapsed()
    );
    let top = &v["overlaps"][0];
    assert_eq!(top["level"], "behaviour", "{v}");
    assert_eq!(top["grafts"], serde_json::json!(["a", "b"]));
    assert!(top["detail"].as_str().unwrap().contains("NameError"), "{v}");
    // Cached: plain radar shows it without re-running.
    assert_eq!(f.json(&[])["overlaps"][0]["level"], "behaviour");
    // Fixing b (calling the new name) clears it.
    edit(&b, "calc.py", "total(x) - rate()", "total(x) - 2");
    let v = f.json(&["--check"]);
    assert!(levels(&v).iter().all(|l| l.0 == "path"), "{v}");
    // Scratch checkouts are gone.
    let radar_dir = std::fs::read_dir(f.home.path().join("roots"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("radar");
    let left: Vec<_> = std::fs::read_dir(&radar_dir)
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    assert!(left.is_empty(), "radar left {left:?}");
}

/// Two grafts whose tests pass alone and fail merged: `a` renames
/// `rate()` and updates its caller, `b` adds a function calling `rate()`.
/// `calc.py` merges cleanly, and merged, b's test fails.
fn seeded_pair(f: &Fixture) -> (PathBuf, PathBuf) {
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "calc.py", "def rate():", "def unit_rate():");
    edit(&a, "calc.py", "x * rate()", "x * unit_rate()");
    std::fs::write(
        b.join("calc.py"),
        format!("{CALC}\n\n\ndef discount(x):\n    return total(x) - rate()\n"),
    )
    .unwrap();
    std::fs::write(
        b.join("test_discount.py"),
        "import calc\nassert calc.discount(5) == 8\n",
    )
    .unwrap();
    (a, b)
}

/// A behaviour check runs under `bash` when it is available and gets a
/// writable home of its own, like Integrate's gate (ADR 0053): arrays,
/// `[[ ... ]]` and a cache under `$HOME` work in `[radar] test`, so the
/// seeded conflict is still measured rather than reported as a broken
/// command.
#[test]
fn a_behaviour_check_runs_under_bash_with_a_writable_home() {
    let toml = r#"[radar]
test = 'files=(test_*.py); for t in ${files[@]}; do [[ -f $t ]] && mkdir -p "$HOME/.cache/godot" && printf x > "$HOME/.cache/godot/hit" && python3 $t || exit 1; done'
timeout_secs = 120
"#;
    let f = Fixture::new(&[
        ("calc.py", CALC),
        ("test_calc.py", "import calc\nassert calc.total(5) == 10\n"),
        ("graft.toml", toml),
    ]);
    let _ = seeded_pair(&f);
    f.ok(&["trust"]);
    let v = f.json(&["--check"]);
    assert_eq!(v["overlaps"][0]["level"], "behaviour", "{v}");
    assert_eq!(v["overlaps"][0]["grafts"], serde_json::json!(["a", "b"]));
    assert!(
        v["overlaps"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("NameError"),
        "{v}"
    );
}

#[test]
fn textual_conflicts_are_reported_without_running_tests() {
    let f = Fixture::new(&[("calc.py", CALC), ("graft.toml", RADAR_TOML)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "calc.py", "x // 10", "x // 5");
    edit(&b, "calc.py", "x // 10", "x // 20");
    f.ok(&["trust"]);
    let v = f.json(&["--check"]);
    assert_eq!(
        levels(&v)[..2],
        [
            ("conflict".to_owned(), "a+b".to_owned(), String::new()),
            ("symbol".to_owned(), "a+b".to_owned(), "tax".to_owned()),
        ]
    );
}

/// AGENTS.md Phase 12 target: Radar adds < 5% to write latency. Radar never
/// runs on the write path; this measures writes in a graft with and without
/// `graft radar --watch` scanning every 100 ms next to them. Reported, not
/// asserted (a target, and the machine's load dominates).
#[test]
fn write_latency_with_radar_watching() {
    let f = Fixture::new(&[("lib.rs", LIB)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&b, "lib.rs", "    1\n", "    2\n");
    let write_many = |round: usize| {
        let start = Instant::now();
        for i in 0..2000 {
            std::fs::write(a.join(format!("f{round}-{i}.txt")), b"x\n").unwrap();
        }
        start.elapsed()
    };
    for (k, interval) in ["1", "0.1"].into_iter().enumerate() {
        let mut without = Vec::new();
        let mut with = Vec::new();
        for round in 0..3 {
            without.push(write_many(k * 10 + round * 2));
            let mut watch = Command::new(env!("CARGO_BIN_EXE_graft"))
                .current_dir(f.repo.path())
                .env("GRAFT_HOME", f.home.path())
                .env_remove("GRAFT_FS")
                .args(["radar", "--watch", "--interval", interval])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(300));
            with.push(write_many(k * 10 + round * 2 + 1));
            let _ = watch.kill();
            let _ = watch.wait();
        }
        without.sort();
        with.sort();
        let ratio = with[1].as_secs_f64() / without[1].as_secs_f64();
        eprintln!(
            "2,000 small writes in a reflink graft: median {:?} alone, {:?} with radar --watch --interval {interval} (x{ratio:.3})",
            without[1], with[1]
        );
    }
}

#[test]
fn notice_prints_the_snippet_for_the_project_type_until_init_radar_adds_it() {
    let f = Fixture::new(&[
        ("lib.rs", LIB),
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
        ),
    ]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "lib.rs", "    1\n", "    10\n");
    edit(&b, "lib.rs", "    1\n", "    11\n");
    let table = f.ok(&["radar"]);
    assert!(
        table.contains(
            "note: behaviour checks are off: graft.toml has no [radar] test; for this Cargo project, add to graft.toml, commit, then run `graft trust`:\n    [radar]\n    test = \"cargo test -q\"\n"
        ),
        "{table}"
    );

    let init = f.ok(&["init", "--radar"]);
    assert!(init.contains("Added to graft.toml:"), "{init}");
    git(f.repo.path(), &["add", "graft.toml"]);
    git(f.repo.path(), &["commit", "-qm", "radar"]);
    let unapproved_a = f.new_graft("c");
    let unapproved_b = f.new_graft("d");
    edit(&unapproved_a, "lib.rs", "    1\n", "    12\n");
    edit(&unapproved_b, "lib.rs", "    1\n", "    13\n");
    let notes = f.json(&[])["notes"].to_string();
    assert!(
        notes.contains("the radar test `cargo test -q` is not approved (graft trust)"),
        "{notes}"
    );
    f.ok(&["trust"]);
    let notes = f.json(&[])["notes"].to_string();
    assert!(
        notes.contains("1 behaviour check(s) not run yet"),
        "{notes}"
    );
    assert!(!notes.contains("c + d: different bases"), "{notes}");
    assert!(!notes.contains("not approved"), "{notes}");
}

/// The paths of the conflict rows, as `(grafts, path)`.
fn conflicts(v: &serde_json::Value) -> Vec<(String, String)> {
    v["overlaps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                format!(
                    "{}+{}",
                    o["grafts"][0].as_str().unwrap(),
                    o["grafts"][1].as_str().unwrap()
                ),
                o["path"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// Andre's (CAPY-1) ask, 2026-12-15: which of a set of grafts would
/// conflict if integrated, before integrating them. No `[radar] test`, no
/// `graft trust`, and nothing written.
#[test]
#[allow(clippy::many_single_char_names)] // f, a, b, c, v: the fixture's grafts
fn forecast_names_the_pairs_that_would_conflict() {
    let f = Fixture::new(&[("lib.py", PY), ("calc.py", CALC)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    let c = f.new_graft("c");
    edit(&a, "lib.py", "return 1", "return 10");
    edit(&b, "lib.py", "return 1", "return 11");
    edit(&c, "calc.py", "x // 10", "x // 5");

    let v = f.json(&["--forecast"]);
    assert_eq!(
        conflicts(&v),
        [("a+b".to_owned(), "lib.py".to_owned())],
        "{v}"
    );
    assert_eq!(v["conflicts"], 1);
    assert_eq!(v["order"], serde_json::json!(["a", "b", "c"]));
    assert_eq!(v["target"]["branch"], "main");
    assert!(
        !v["overlaps"][0]["detail"].as_str().unwrap().is_empty(),
        "{v}"
    );

    // A given set: only these grafts, in this order.
    let v = f.json(&["--forecast", "c", "b"]);
    assert_eq!(v["order"], serde_json::json!(["c", "b"]));
    assert!(conflicts(&v).is_empty(), "{v}");
    let v = f.json(&["--forecast", "b", "a"]);
    assert_eq!(
        conflicts(&v),
        [("b+a".to_owned(), "lib.py".to_owned())],
        "{v}"
    );

    // Text, too, and nothing was written: no scratch, no changed graft.
    let text = f.ok(&["radar", "--forecast"]);
    assert!(
        text.contains("conflict") && text.contains("lib.py"),
        "{text}"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("lib.py"))
            .unwrap()
            .matches("return 10")
            .count(),
        1
    );
    let root_dir = std::fs::read_dir(f.home.path().join("roots"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(!root_dir.join("forecast").exists(), "forecast left scratch");
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(f.repo.path())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&dirty.stdout), "");
}

#[test]
fn forecast_reports_a_conflict_with_root_when_root_moved() {
    let f = Fixture::new(&[("lib.py", PY)]);
    let a = f.new_graft("a");
    edit(&a, "lib.py", "return 1", "return 10");
    // Root moves under the graft: the graft's base is no longer Root's head.
    edit(f.repo.path(), "lib.py", "return 1", "return 99");
    git(f.repo.path(), &["add", "-A"]);
    git(f.repo.path(), &["commit", "-qm", "root moves"]);
    let v = f.json(&["--forecast"]);
    assert_eq!(
        conflicts(&v),
        [("Root (main)+a".to_owned(), "lib.py".to_owned())],
        "{v}"
    );
}

#[test]
fn forecast_says_so_when_a_set_merges_cleanly() {
    let f = Fixture::new(&[("lib.py", PY)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "lib.py", "return 1", "return 10");
    edit(&b, "lib.py", "def two", "def second");
    let v = f.json(&["--forecast"]);
    assert_eq!(v["conflicts"], 0);
    assert!(f.ok(&["radar", "--forecast"]).contains("No conflicts"));
    // A never-committed graft is forecast from its working tree, and so is
    // one with nothing changed yet.
    let v = f.json(&["--forecast", "a", "b"]);
    assert_eq!(v["order"], serde_json::json!(["a", "b"]));
}

#[test]
fn forecast_refuses_grafts_it_cannot_forecast() {
    let f = Fixture::new(&[("lib.py", PY)]);
    f.new_graft("a");
    let out = f
        .cmd()
        .args(["radar", "--forecast", "nope"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no graft named nope"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
