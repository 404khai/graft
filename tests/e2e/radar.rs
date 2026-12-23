//! `graft radar`: overlapping work across live grafts (AGENTS.md Phase 12,
//! ADR 0016), on reflink grafts (the default backend).

// Timings belong in CI logs.
#![allow(clippy::print_stderr)]

use std::fmt::Write as _;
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
            let path = repo.path().join(p);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, c).unwrap();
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
        early.starts_with("No overlaps between live grafts of this Root.\n"),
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
    // The note names the file it means and says it is not there at all.
    assert!(
        table.contains("there is no ")
            && table.contains("graft.toml at the top of this graft's base"),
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
        table.contains("behaviour checks are off: there is no ")
            && table.contains("graft.toml at the top of this graft's base")
            && table.contains(
                "; for this Cargo project, add to graft.toml and commit, then run `graft trust`:\n    [radar]\n    test = \"cargo test -q\"\n"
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
    assert_eq!(crate::porcelain(f.repo.path()), "");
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

/// Astrix's (ASTR-1) field report 3, 2026-12-16: radar named the file two
/// grafts shared (`path no-orbs + studio-eyes web/src/docs/Docs.tsx`) but
/// not whether the changes met, so the crew fetched the sibling branch to
/// read its diff. Hunk detail answers it from radar alone (GRAF-44).
#[test]
fn hunk_ranges_tell_disjoint_edits_from_colliding_ones() {
    const DOCS: &str = "web/src/docs/Docs.tsx";
    let mut docs = String::new();
    for n in 1..=300 {
        let _ = writeln!(docs, "line {n}");
    }
    let f = Fixture::new(&[(DOCS, &docs)]);
    let a = f.new_graft("no-orbs");
    let b = f.new_graft("studio-eyes");
    edit(&a, DOCS, "line 247\n", "no orbs 247\n");
    edit(&a, DOCS, "line 248\n", "no orbs 248\n");
    edit(&b, DOCS, "line 14\n", "studio 14\n");
    edit(&b, DOCS, "line 201\n", "studio 201\n");
    edit(&b, DOCS, "line 202\n", "studio 202\n");
    edit(&b, DOCS, "line 203\n", "studio 203\n");

    // Far apart: the same file, and no line in common.
    let table = f.ok(&["radar"]);
    assert!(
        table.contains("disjoint: no-orbs 1 (247–248); studio-eyes 2 (14, 201–203)"),
        "{table}"
    );
    let v = f.json(&[]);
    let row = &v["overlaps"][0];
    assert_eq!(row["level"], "path", "{v}");
    assert_eq!(row["hunks"]["verdict"], "disjoint", "{v}");
    assert_eq!(row["hunks"]["grafts"][0]["graft"], "no-orbs", "{v}");
    assert_eq!(row["hunks"]["grafts"][0]["count"], 1, "{v}");
    assert_eq!(
        row["hunks"]["grafts"][0]["ranges"],
        serde_json::json!([{"start": 247, "end": 248}]),
        "{v}"
    );
    assert_eq!(row["hunks"]["grafts"][1]["count"], 2, "{v}");
    assert_eq!(
        row["hunks"]["grafts"][1]["ranges"],
        serde_json::json!([{"start": 14, "end": 14}, {"start": 201, "end": 203}]),
        "{v}"
    );

    // --diff shows the hunks themselves, as `graft diff` prints them.
    let diff = f.ok(&["radar", "--diff"]);
    assert!(
        diff.contains("hunks, as `graft diff` shows them:"),
        "{diff}"
    );
    assert!(
        diff.contains(&format!("diff --git a/{DOCS} b/{DOCS}")),
        "{diff}"
    );
    assert!(diff.contains("    -line 247\n"), "{diff}");
    assert!(diff.contains("    +no orbs 247\n"), "{diff}");
    assert!(diff.contains("    -line 14\n"), "{diff}");
    assert!(diff.contains("    +studio 14\n"), "{diff}");

    // One line in common turns the verdict, and only that file's detail.
    edit(&a, DOCS, "line 202\n", "no orbs 202\n");
    let table = f.ok(&["radar"]);
    assert!(
        table.contains("overlaps: no-orbs 2 (202, 247–248); studio-eyes 2 (14, 201–203)"),
        "{table}"
    );
    let v = f.json(&[]);
    assert_eq!(v["overlaps"][0]["hunks"]["verdict"], "overlaps", "{v}");
    // The grafts' own verdicts are unchanged: still a path overlap.
    assert_eq!(v["overlaps"][0]["level"], "path", "{v}");
}

/// A rename is a delete and an add, so it meets a change to the file it
/// moved; a deletion meets every change to the file; a binary file has no
/// lines to compare.
#[test]
fn renames_binaries_and_deletions_get_a_verdict() {
    let f = Fixture::new(&[
        ("src/a.txt", "one\ntwo\nthree\n"),
        ("src/keep.txt", "one\ntwo\nthree\n"),
        ("logo.png", "\u{89}PNG\0one\n"),
    ]);
    let named = f.new_graft("named");
    let other = f.new_graft("other");
    git(&named, &["mv", "src/a.txt", "src/b.txt"]);
    edit(&other, "src/a.txt", "two\n", "TWO\n");
    let gone = f.new_graft("gone");
    std::fs::remove_file(gone.join("src/keep.txt")).unwrap();
    let keeper = f.new_graft("keeper");
    edit(&keeper, "src/keep.txt", "two\n", "TWO\n");
    let png_a = f.new_graft("png-a");
    let png_b = f.new_graft("png-b");
    std::fs::write(png_a.join("logo.png"), "\u{89}PNG\0two\n").unwrap();
    std::fs::write(png_b.join("logo.png"), "\u{89}PNG\0three\n").unwrap();

    let v = f.json(&[]);
    let rows: Vec<(String, String, String)> = v["overlaps"]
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
                o["hunks"]["verdict"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "gone+keeper".to_owned(),
                "src/keep.txt".to_owned(),
                "overlaps".to_owned()
            ),
            (
                "named+other".to_owned(),
                "src/a.txt".to_owned(),
                "overlaps".to_owned()
            ),
            (
                "png-a+png-b".to_owned(),
                "logo.png".to_owned(),
                "binary".to_owned()
            ),
        ],
        "{v}"
    );
    let png = &v["overlaps"][2]["hunks"]["grafts"];
    assert_eq!(png[0]["count"], 0, "no lines in a binary file: {v}");
    assert_eq!(png[0]["ranges"], serde_json::json!([]), "{v}");
    assert_eq!(png[0]["binary"], true, "{v}");

    let table = f.ok(&["radar"]);
    assert!(table.contains("binary: png-a; png-b"), "{table}");
    assert!(
        table.contains("overlaps: gone deleted; keeper 1 (2)"),
        "{table}"
    );
    assert!(
        table.contains("overlaps: named deleted; other 1 (2)"),
        "{table}"
    );
    assert!(
        !table
            .lines()
            .any(|l| l.starts_with("path ") && l.contains("src/b.txt")),
        "the rename's new path is no one else's: {table}"
    );
}

/// The JSON that `graft radar` already printed keeps every key it had, and
/// gains `hunks` only where there are lines to report: the shape a reader
/// or agent already parses does not move under it.
#[test]
#[allow(clippy::many_single_char_names)] // f, a, b, c, d, v: the fixture's grafts
fn json_keeps_its_keys_and_adds_hunks_additively() {
    const DOCS: &str = "web/src/docs/Docs.tsx";
    let mut docs = String::new();
    for n in 1..=40 {
        let _ = writeln!(docs, "line {n}");
    }
    let f = Fixture::new(&[(DOCS, &docs)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, DOCS, "line 10\n", "a 10\n");
    edit(&b, DOCS, "line 30\n", "b 30\n");
    let v = f.json(&[]);
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["notes", "overlaps", "second_roots", "work"], "{v}");
    let row = v["overlaps"][0].as_object().unwrap();
    let row_keys: Vec<&str> = row.keys().map(String::as_str).collect();
    assert_eq!(
        row_keys,
        ["detail", "grafts", "hunks", "level", "path", "symbols"],
        "{v}"
    );
    assert_eq!(row["detail"], "disjoint: a 1 (10); b 1 (30)", "{v}");

    // A forecast row names a conflict rather than a file's hunks, so it
    // carries no `hunks` key at all.
    let c = f.new_graft("c");
    let d = f.new_graft("d");
    edit(&c, DOCS, "line 10\n", "c 10\n");
    edit(&d, DOCS, "line 10\n", "d 10\n");
    let forecast = f.json(&["--forecast"]);
    let frow = forecast["overlaps"][0].as_object().unwrap();
    let fkeys: Vec<&str> = frow.keys().map(String::as_str).collect();
    assert_eq!(
        fkeys,
        ["detail", "grafts", "level", "path", "symbols"],
        "{forecast}"
    );
}

/// When the file is there but has no `[radar] test`, the note names it,
/// says which commit it read, and says what is missing from it.
#[test]
fn notice_names_the_graft_toml_it_means_and_what_it_lacks() {
    let f = Fixture::new(&[
        ("lib.rs", LIB),
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
        ),
    ]);
    std::fs::write(
        f.repo.path().join("graft.toml"),
        "# nothing configured yet\n",
    )
    .unwrap();
    git(f.repo.path(), &["add", "graft.toml"]);
    git(f.repo.path(), &["commit", "-qm", "blueprint"]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    edit(&a, "lib.rs", "    1\n", "    10\n");
    edit(&b, "lib.rs", "    1\n", "    11\n");
    let table = f.ok(&["radar"]);
    assert!(
        table.contains("behaviour checks are off: ")
            && table.contains("/graft.toml (base ")
            && table.contains(") has no [radar] test"),
        "the note names the file and the base it read: {table}"
    );
    assert!(table.contains("add to graft.toml and commit"), "{table}");
}

/// The Root a directory belongs to, as `graft root --json` names it.
fn root_id(home: &Path, dir: &Path) -> String {
    let out = graft(home)
        .args(["root", "--json"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "graft root in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v["root"].as_str().unwrap().to_owned()
}

/// Two Roots for one repository on one machine, each holding a live graft:
/// the case radar cannot see across (ADR 0074). The first Root is
/// registered from a worktree, then the worktree is removed and the
/// repository registers again, which is the second Root this machine
/// reports.
struct TwoRoots {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
    elsewhere: tempfile::TempDir,
    worktree: PathBuf,
    other: String,
}

impl TwoRoots {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        let elsewhere = tempfile::tempdir().unwrap();
        // Canonical, so macOS's /private/var and /var do not read as two
        // paths: the record keeps the path the Root was registered from.
        let worktree = elsewhere.path().canonicalize().unwrap().join("wt");
        git(
            repo.path(),
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_str().unwrap(),
                "-b",
                "feat",
            ],
        );
        graft(home.path())
            .arg("init")
            .current_dir(&worktree)
            .assert()
            .success();
        let other = root_id(home.path(), &worktree);
        let alpha = new_graft_at(home.path(), &worktree, "alpha");
        std::fs::write(alpha.join("README.md"), "from the other Root\n").unwrap();
        git(
            repo.path(),
            &["worktree", "remove", "--force", worktree.to_str().unwrap()],
        );
        graft(home.path())
            .arg("init")
            .current_dir(repo.path())
            .assert()
            .success();
        let this = root_id(home.path(), repo.path());
        assert_ne!(other, this);
        let beta = new_graft_at(home.path(), repo.path(), "beta");
        std::fs::write(beta.join("README.md"), "from this Root\n").unwrap();
        Self {
            home,
            repo,
            elsewhere,
            worktree,
            other,
        }
    }

    fn run(&self, args: &[&str]) -> String {
        let out = graft(self.home.path())
            .args(args)
            .current_dir(self.repo.path())
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.run(args)).unwrap()
    }
}

/// `graft radar` searches one Root, so a graft of the same repository under
/// another Root can collide with these and radar cannot see it. The report
/// names the Root it did not search instead of leaving "no overlaps" alone,
/// and the JSON carries it under its own key.
#[test]
fn radar_names_the_other_root_of_this_repository_it_did_not_search() {
    let t = TwoRoots::new();
    let text = t.run(&["radar"]);
    assert!(
        text.contains(&t.other) && text.contains("did not search"),
        "the warning names the other Root: {text}"
    );
    assert!(
        text.contains("a graft there can collide with these and radar cannot see it"),
        "{text}"
    );
    assert!(
        text.contains("the checkout it was registered from is gone"),
        "the warning says why that Root is there: {text}"
    );
    // The green verdict is qualified by both the warning and its own scope.
    assert!(
        text.contains("No overlaps between live grafts of this Root."),
        "{text}"
    );

    let v = t.json(&["radar", "--json"]);
    assert_eq!(v["overlaps"].as_array().unwrap().len(), 0, "{v}");
    assert_eq!(v["second_roots"][0]["root"], t.other, "{v}");
    assert_eq!(
        v["second_roots"][0]["path"],
        t.worktree.display().to_string(),
        "{v}"
    );
    assert_eq!(v["second_roots"][0]["path_state"], "missing", "{v}");
}

/// `--check` and `--forecast` search the same one Root, and forecast
/// promises even less: it says so, and its JSON carries the Roots too.
#[test]
fn check_and_forecast_name_the_root_they_did_not_search() {
    let t = TwoRoots::new();
    let checked = t.run(&["radar", "--check"]);
    assert!(checked.contains(&t.other), "{checked}");

    let forecast = t.run(&["radar", "--forecast"]);
    assert!(
        forecast.contains(&t.other) && forecast.contains("radar --forecast cannot see it"),
        "{forecast}"
    );
    assert!(
        forecast.contains("No conflicts among these grafts:"),
        "forecast's promise is bounded to the grafts it names: {forecast}"
    );
    let vf = t.json(&["radar", "--forecast", "--json"]);
    assert_eq!(vf["second_roots"][0]["root"], t.other, "{vf}");
}

/// A graft of `name` in the Root of `dir`, and its directory.
fn new_graft_at(home: &Path, dir: &Path, name: &str) -> PathBuf {
    graft(home)
        .args(["new", name, "--backend", "reflink"])
        .current_dir(dir)
        .assert()
        .success();
    let out = graft(home)
        .args(["path", name])
        .current_dir(dir)
        .output()
        .unwrap();
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
}

/// One Root on the machine: nothing to say about Roots radar did not
/// search, so the report says nothing and the key is an empty list.
#[test]
fn radar_says_nothing_about_roots_when_this_repository_has_one() {
    let f = Fixture::new(&[("lib.rs", LIB)]);
    let a = f.new_graft("a");
    edit(&a, "lib.rs", "    1\n", "    10\n");
    let text = f.ok(&["radar"]);
    assert!(!text.contains("warning:"), "{text}");
    assert!(text.contains("No overlaps between live grafts of this Root."));
    let v = f.json(&[]);
    assert_eq!(v["second_roots"].as_array().unwrap().len(), 0, "{v}");
    let forecast = f.json(&["--forecast"]);
    assert_eq!(
        forecast["second_roots"].as_array().unwrap().len(),
        0,
        "{forecast}"
    );
}

/// Two Roots on the machine, of different repositories: neither is the same
/// repository as the other, so radar has nothing else to warn about.
#[test]
fn radar_does_not_warn_about_a_root_of_another_repository() {
    let home = tempfile::tempdir().unwrap();
    let one = git_repo();
    let two = git_repo();
    for repo in [one.path(), two.path()] {
        graft(home.path())
            .arg("init")
            .current_dir(repo)
            .assert()
            .success();
        graft(home.path())
            .args(["new", "w", "--backend", "reflink"])
            .current_dir(repo)
            .assert()
            .success();
    }
    let dir = PathBuf::from(
        String::from_utf8(
            graft(home.path())
                .args(["path", "w"])
                .current_dir(one.path())
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim(),
    );
    std::fs::write(dir.join("README.md"), "changed\n").unwrap();
    let text = String::from_utf8(
        graft(home.path())
            .arg("radar")
            .current_dir(one.path())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(!text.contains("warning:"), "{text}");
}
