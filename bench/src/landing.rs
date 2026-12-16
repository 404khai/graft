//! The landing path: getting an agent's change into git history.
//!
//! Two operations are compared, on identical repositories and an identical
//! change (one edited file plus one new file):
//!
//! - **land**: the change becomes a branch and is pushed, ready for review.
//!   Graft: `graft materialize --branch --push`. Worktree and shared clone:
//!   `git add`, `git commit`, `git push` of that branch.
//! - **merge**: the change lands on the branch Root has checked out.
//!   Graft: `graft integrate` with a test gate. Worktree and shared clone:
//!   `git merge --no-ff` followed by the same test gate, so both sides run
//!   the same work.
//!
//! Each method's pushed branch and merged `main` are compared by tree hash:
//! the same change must produce the same content whichever workspace it was
//! made in. A mismatch is reported, never hidden.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail};

use crate::fixture::{self, Kind, Spec};
use crate::report::{Stat, TIME_FLOOR_S, TOLERANCE};

/// An operation on the landing path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandOp {
    /// Branch the change and push it.
    Land,
    /// Merge the change into the checked-out branch, through the test gate.
    Merge,
}

impl LandOp {
    /// Every operation, in order.
    pub const ALL: [Self; 2] = [Self::Land, Self::Merge];

    /// The name used in results.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Land => "land-branch-push",
            Self::Merge => "merge-to-main",
        }
    }

    fn order(name: &str) -> usize {
        Self::ALL
            .iter()
            .position(|o| o.name() == name)
            .unwrap_or(usize::MAX)
    }
}

/// One row of `landing.csv`.
#[derive(Debug, Clone, PartialEq)]
pub struct LandRow {
    /// 1-based run number.
    pub run: usize,
    /// Fixture name.
    pub fixture: String,
    /// Method name.
    pub method: String,
    /// Operation name.
    pub op: String,
    /// Seconds, or why there is no number.
    pub median_s: f64,
    /// Fastest sample.
    pub min_s: f64,
    /// Slowest sample.
    pub max_s: f64,
    /// Timed samples.
    pub samples: usize,
    /// The tree hash the operation produced, for the correctness check.
    pub tree: String,
    /// Free-form status: `ok` or the error.
    pub status: String,
}

/// CSV header, matching [`LandRow::to_csv`].
pub const CSV_HEADER: &str = "run,fixture,method,op,median_s,min_s,max_s,samples,tree,status";

impl LandRow {
    /// The row as a CSV line (no newline).
    #[must_use]
    pub fn to_csv(&self) -> String {
        if self.status == "ok" {
            format!(
                "{},{},{},{},{:.4},{:.4},{:.4},{},{},{}",
                self.run,
                self.fixture,
                self.method,
                self.op,
                self.median_s,
                self.min_s,
                self.max_s,
                self.samples,
                self.tree,
                self.status
            )
        } else {
            let head = format!("{},{},{},{}", self.run, self.fixture, self.method, self.op);
            let tail = [""; 4].join(",");
            format!(
                "{head},{tail},{},{}",
                self.tree,
                crate::report::csv_field(&self.status)
            )
        }
    }

    /// Parses a line written by [`LandRow::to_csv`].
    ///
    /// # Errors
    ///
    /// If the line is malformed.
    pub fn from_csv(line: &str) -> anyhow::Result<Self> {
        let f = crate::report::split_csv(line);
        anyhow::ensure!(f.len() == 10, "expected 10 fields, got {}: {line}", f.len());
        let ok = f[9] == "ok";
        Ok(Self {
            run: f[0].parse()?,
            fixture: f[1].clone(),
            method: f[2].clone(),
            op: f[3].clone(),
            median_s: if ok { f[4].parse()? } else { 0.0 },
            min_s: if ok { f[5].parse()? } else { 0.0 },
            max_s: if ok { f[6].parse()? } else { 0.0 },
            samples: if ok { f[7].parse()? } else { 0 },
            tree: f[8].clone(),
            status: f[9].clone(),
        })
    }
}

/// Reads every row of a `landing.csv`.
///
/// # Errors
///
/// If the file cannot be read or a row is malformed.
pub fn read_csv(path: &Path) -> anyhow::Result<Vec<LandRow>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(LandRow::from_csv)
        .collect()
}

fn out(cmd: &mut Command) -> anyhow::Result<String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let o = cmd.output().with_context(|| format!("running {program}"))?;
    if !o.status.success() {
        let stderr = String::from_utf8_lossy(&o.stderr);
        let stdout = String::from_utf8_lossy(&o.stdout);
        let why = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        bail!("{program} failed ({}): {why}", o.status);
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

fn quiet(cmd: &mut Command) -> anyhow::Result<()> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let o = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| format!("running {program}"))?;
    if !o.status.success() {
        bail!(
            "{program} failed ({}): {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    Ok(())
}

/// One method's workspace for the landing path.
struct Land {
    /// The Root: a per-cell clone whose `origin` is a per-cell bare repo.
    root: PathBuf,
    /// The agent's workspace.
    ws: PathBuf,
    /// Set for grafts.
    graft_name: Option<String>,
    /// The `graft` binary and this cell's `GRAFT_HOME`.
    graft: PathBuf,
    home: PathBuf,
}

impl Land {
    fn graft_cmd(&self, args: &[&str]) -> Command {
        let mut c = crate::command(&self.graft, &self.root);
        c.args(args)
            .env("GRAFT_HOME", &self.home)
            .env_remove("GRAFT_LOG");
        c
    }

    fn graft_run(&self, args: &[&str]) -> anyhow::Result<String> {
        out(&mut self.graft_cmd(args))
    }
}

fn setup(
    method: &str,
    graft: &Path,
    fixture: &Path,
    cell: &Path,
    spec: &Spec,
) -> anyhow::Result<Land> {
    std::fs::create_dir_all(cell)?;
    let origin = cell.join("origin.git");
    out(crate::command("git", cell)
        .args(["init", "-q", "--bare"])
        .arg(&origin))?;
    let root = cell.join("root");
    out(crate::command("git", cell)
        .args(["clone", "-q"])
        .arg(fixture)
        .arg(&root))?;
    out(crate::command("git", &root)
        .args(["remote", "set-url", "origin"])
        .arg(&origin))?;
    out(crate::command("git", &root).args(["push", "-q", "-u", "origin", "HEAD:main"]))?;
    out(crate::command("git", &origin).args(["symbolic-ref", "HEAD", "refs/heads/main"]))?;
    // Keep the fixture's user away from the bench's identity.
    quiet(crate::command("git", &root).args(["config", "user.email", "bench@graft.invalid"]))?;
    quiet(crate::command("git", &root).args(["config", "user.name", "graft-bench"]))?;

    let home = cell.join("graft-home");
    let mut land = Land {
        root: root.clone(),
        ws: PathBuf::new(),
        graft_name: None,
        graft: graft.to_owned(),
        home,
    };
    match method {
        "graft" | "graft-fuse" => {
            land.graft_run(&["init"])?;
            if spec.kind == Kind::Node {
                land.graft_run(&["trust"])?;
            }
            let backend = if method == "graft" { "reflink" } else { "fuse" };
            land.graft_run(&["new", "agent0", "--backend", backend])?;
            let path = land.graft_run(&["path", "agent0"])?;
            land.ws = PathBuf::from(path);
            land.graft_name = Some("agent0".to_owned());
        }
        "worktree" => {
            let ws = cell.join("ws");
            out(crate::command("git", &root)
                .args(["worktree", "add", "-q", "--detach"])
                .arg(&ws)
                .arg("HEAD"))?;
            land.ws = ws;
        }
        _ => {
            let ws = cell.join("ws");
            out(crate::command("git", cell)
                .args(["clone", "-q", "--shared"])
                .arg(&root)
                .arg(&ws))?;
            // A shared clone's origin is the Root it came from; point it at
            // the bare remote so its push is a real landing.
            out(crate::command("git", &ws)
                .args(["remote", "set-url", "origin"])
                .arg(&origin))?;
            land.ws = ws;
        }
    }
    // A real Root has its dependencies installed; so does this clone, so the
    // worktree path can run the same test gate as the graft path. Untimed.
    if spec.kind == Kind::Node {
        quiet(crate::command("npm", &root).args([
            "ci",
            "--offline",
            "--no-audit",
            "--no-fund",
            "--ignore-scripts",
        ]))?;
    }
    Ok(land)
}

/// Applies the same change in every method's workspace.
fn change(land: &Land, spec: &Spec) -> anyhow::Result<()> {
    let rel = fixture::edited_path(spec);
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(land.ws.join(&rel))
        .with_context(|| format!("editing {}", rel.display()))?;
    writeln!(f, "// graft-bench landing change")?;
    std::fs::write(
        land.ws.join("bench-landing.txt"),
        "graft-bench landing change\n",
    )?;
    Ok(())
}

/// The tree hash `rev` points at: what the content is, regardless of who
/// committed it or when.
fn tree_of(dir: &Path, rev: &str) -> anyhow::Result<String> {
    out(crate::command("git", dir)
        .args(["rev-parse"])
        .arg(format!("{rev}^{{tree}}")))
    .map(|s| s.split_whitespace().next().unwrap_or("").to_owned())
}

/// Fetches the pushed branch into the Root clone, so it can be inspected and
/// merged there whatever the method.
fn fetch_landed(land: &Land) -> anyhow::Result<()> {
    out(crate::command("git", &land.root).args([
        "fetch",
        "-q",
        "origin",
        "bench-land:refs/remotes/origin/bench-land",
    ]))?;
    Ok(())
}

fn push_branch(land: &Land) -> anyhow::Result<()> {
    if land.graft_name.is_some() {
        land.graft_run(&[
            "materialize",
            "agent0",
            "--branch",
            "bench-land",
            "--push",
            "origin",
        ])?;
    } else {
        quiet(crate::command("git", &land.ws).args(["add", "-A"]))?;
        quiet(crate::command("git", &land.ws).args([
            "commit",
            "-q",
            "-m",
            "bench: land the agent's change",
        ]))?;
        quiet(crate::command("git", &land.ws).args([
            "push",
            "-q",
            "origin",
            "HEAD:refs/heads/bench-land",
        ]))?;
    }
    Ok(())
}

fn merge_into_main(land: &Land, spec: &Spec) -> anyhow::Result<()> {
    let argv = spec.test_argv();
    if land.graft_name.is_some() {
        let mut integrate_args = vec!["integrate", "agent0", "--test"];
        let gate = argv.join(" ");
        integrate_args.push(&gate);
        // Root has `main` checked out; let graft fast-forward it.
        integrate_args.push("--update-checkout");
        land.graft_run(&integrate_args)?;
    } else {
        fetch_landed(land)?;
        quiet(crate::command("git", &land.root).args([
            "merge",
            "--no-ff",
            "-q",
            "-m",
            "bench: merge the agent's branch",
            "origin/bench-land",
        ]))?;
        quiet(crate::command(argv[0], &land.root).args(&argv[1..]))?;
    }
    Ok(())
}

/// Runs one method once — both operations — recording rows for `run_no`.
///
/// The caller interleaves rounds of every method and reverses their order on
/// even rounds: whatever runs second in a round pays for the first one's
/// footprint, which on a loop-mounted volume is 70-120 ms of a landing. The
/// earlier shape (every run of one method, then every run of the next) let
/// that cost fall on whichever method happened to be last.
///
/// # Errors
///
/// Only if the results cannot be written; a failing method is a recorded
/// row, not an error.
pub fn run_round(
    method: &str,
    run_no: usize,
    graft: &Path,
    fixture_dir: &Path,
    work: &Path,
    spec: &Spec,
    emit: impl FnMut(LandRow) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut emit = emit;
    {
        let cell = work.join(format!("land-{}-{method}", spec.name));
        let _ = std::fs::remove_dir_all(&cell);
        let prepared = setup(method, graft, fixture_dir, &cell, spec)
            .and_then(|land| change(&land, spec).map(|()| land));
        let land = match prepared {
            Ok(l) => l,
            Err(e) => {
                for op in LandOp::ALL {
                    emit(LandRow {
                        run: run_no,
                        fixture: spec.name.to_owned(),
                        method: method.to_owned(),
                        op: op.name().to_owned(),
                        median_s: 0.0,
                        min_s: 0.0,
                        max_s: 0.0,
                        samples: 0,
                        tree: String::new(),
                        status: format!("setup failed: {e:#}"),
                    })?;
                }
                let _ = std::fs::remove_dir_all(&cell);
                return Ok(());
            }
        };

        let started = std::time::Instant::now();
        let op = push_branch(&land);
        let elapsed = started.elapsed().as_secs_f64();
        let tree = if op.is_ok() {
            fetch_landed(&land).ok();
            tree_of(&land.root, "refs/remotes/origin/bench-land").unwrap_or_default()
        } else {
            String::new()
        };
        emit(LandRow {
            run: run_no,
            fixture: spec.name.to_owned(),
            method: method.to_owned(),
            op: LandOp::Land.name().to_owned(),
            median_s: elapsed,
            min_s: elapsed,
            max_s: elapsed,
            samples: 1,
            tree,
            status: op.map_or_else(|e| format!("{e:#}"), |()| "ok".to_owned()),
        })?;

        let started = std::time::Instant::now();
        let op = merge_into_main(&land, spec);
        let elapsed = started.elapsed().as_secs_f64();
        let tree = if op.is_ok() {
            tree_of(&land.root, "HEAD").unwrap_or_default()
        } else {
            String::new()
        };
        emit(LandRow {
            run: run_no,
            fixture: spec.name.to_owned(),
            method: method.to_owned(),
            op: LandOp::Merge.name().to_owned(),
            median_s: elapsed,
            min_s: elapsed,
            max_s: elapsed,
            samples: 1,
            tree,
            status: op.map_or_else(|e| format!("{e:#}"), |()| "ok".to_owned()),
        })?;

        if land.graft_name.is_some() {
            let _ = land.graft_run(&["prune", "agent0", "--force", "--wait"]);
        }
        let _ = std::fs::remove_dir_all(&cell);
    }
    Ok(())
}

fn fmt_secs(s: f64) -> String {
    if s < 1.0 {
        format!("{:.0} ms", s * 1000.0)
    } else {
        format!("{s:.2} s")
    }
}

/// Renders `landing.md`: per fixture, one row per operation and one column
/// per method, then the correctness check.
#[must_use]
pub fn summary(rows: &[LandRow], header: &str) -> String {
    let mut fixtures: Vec<&str> = rows.iter().map(|r| r.fixture.as_str()).collect();
    fixtures.sort_by_key(|f| crate::report::fixture_order(f));
    fixtures.dedup();
    let mut methods: Vec<&str> = rows.iter().map(|r| r.method.as_str()).collect();
    methods.sort_by_key(|m| crate::report::method_order(m));
    methods.dedup();
    let mut out = String::from(header);
    out.push_str(&render_tables(rows, &fixtures, &methods));
    out.push_str(&render_content_check(rows, &fixtures));
    out
}

fn render_tables(rows: &[LandRow], fixtures: &[&str], methods: &[&str]) -> String {
    let mut out = String::new();
    for fixture in fixtures {
        let _ = write!(
            out,
            "\n## {fixture}\n\n| operation | {} |\n| --- |{}\n",
            methods.join(" | "),
            " ---: |".repeat(methods.len())
        );
        let mut ops: Vec<&str> = rows
            .iter()
            .filter(|r| r.fixture == *fixture)
            .map(|r| r.op.as_str())
            .collect();
        ops.sort_by_key(|w| LandOp::order(w));
        ops.dedup();
        for op in ops {
            let _ = write!(out, "| {op} |");
            for m in methods {
                let cell: Vec<&LandRow> = rows
                    .iter()
                    .filter(|r| r.fixture == *fixture && r.method == *m && r.op == op)
                    .collect();
                let ok: Vec<f64> = cell
                    .iter()
                    .filter(|r| r.status == "ok")
                    .map(|r| r.median_s)
                    .collect();
                if ok.is_empty() {
                    let why = cell
                        .iter()
                        .find(|r| r.status != "ok")
                        .map_or("—", |r| r.status.as_str());
                    let _ = write!(out, " {why} |");
                } else {
                    let s = Stat::of(&ok);
                    let mut text = fmt_secs(s.median);
                    if ok.len() > 1 {
                        let pct = s.spread * 100.0;
                        if s.spread > TOLERANCE && s.median >= TIME_FLOOR_S {
                            let _ = write!(text, " ±{pct:.0}% ⚠");
                        } else {
                            let _ = write!(text, " ±{pct:.0}%");
                        }
                    }
                    let _ = write!(out, " {text} |");
                }
            }
            out.push('\n');
        }
    }
    out
}

fn render_content_check(rows: &[LandRow], fixtures: &[&str]) -> String {
    let mut out = String::new();
    let _ = write!(out, "\n## Same change, same content\n\n");
    let mut disagreements = 0;
    for fixture in fixtures {
        for op in LandOp::ALL {
            let mut trees: Vec<(String, String)> = rows
                .iter()
                .filter(|r| {
                    r.fixture == *fixture
                        && r.op == op.name()
                        && r.status == "ok"
                        && !r.tree.is_empty()
                })
                .map(|r| (r.tree.clone(), r.method.clone()))
                .collect();
            trees.sort_unstable();
            trees.dedup();
            let distinct: Vec<&str> = {
                let mut t: Vec<&str> = trees.iter().map(|(tree, _)| tree.as_str()).collect();
                t.dedup();
                t
            };
            match distinct.as_slice() {
                [] => {
                    let _ = writeln!(out, "- {fixture} {}: no method landed", op.name());
                }
                [one] => {
                    let _ = writeln!(
                        out,
                        "- {fixture} {}: every method produced tree `{one}`",
                        op.name()
                    );
                }
                many => {
                    disagreements += 1;
                    let _ = writeln!(
                        out,
                        "- {fixture} {}: **methods disagree**: {}",
                        op.name(),
                        many.iter()
                            .map(|tree| format!(
                                "`{tree}` from {}",
                                trees
                                    .iter()
                                    .filter(|(t, _)| t == tree)
                                    .map(|(_, m)| m.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ))
                            .collect::<Vec<_>>()
                            .join("; ")
                    );
                }
            }
        }
    }
    if disagreements == 0 {
        out.push_str("\nEvery method produced identical content on every fixture.\n");
    } else {
        let _ = writeln!(
            out,
            "\n{disagreements} operation(s) produced different content between methods."
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trips() {
        let row = LandRow {
            run: 1,
            fixture: "rust".into(),
            method: "graft".into(),
            op: LandOp::Land.name().into(),
            median_s: 0.4,
            min_s: 0.4,
            max_s: 0.4,
            samples: 1,
            tree: "abc".into(),
            status: "ok".into(),
        };
        assert_eq!(LandRow::from_csv(&row.to_csv()).unwrap(), row);
        // A failed row keeps its status; numbers are absent, so they read
        // back as zero rather than a fabricated measurement.
        let failed = LandRow {
            median_s: 0.0,
            min_s: 0.0,
            max_s: 0.0,
            samples: 0,
            status: "git push failed: \"nope\"".into(),
            ..row.clone()
        };
        assert_eq!(LandRow::from_csv(&failed.to_csv()).unwrap(), failed);
    }

    #[test]
    fn tables_put_a_real_newline_after_the_separator() {
        let rows = [
            LandRow {
                run: 1,
                fixture: "rust".into(),
                method: "graft".into(),
                op: LandOp::Land.name().into(),
                median_s: 0.4,
                min_s: 0.4,
                max_s: 0.4,
                samples: 1,
                tree: "abc".into(),
                status: "ok".into(),
            },
            LandRow {
                run: 1,
                fixture: "rust".into(),
                method: "worktree".into(),
                op: LandOp::Land.name().into(),
                median_s: 0.5,
                min_s: 0.5,
                max_s: 0.5,
                samples: 1,
                tree: "abc".into(),
                status: "ok".into(),
            },
        ];
        let md = summary(&rows, "# L\n");
        assert!(!md.contains(r"\n"), "escaped newline in table: {md}");
        assert!(md.contains("| --- | ---: | ---: |\n| "), "{md}");
    }

    #[test]
    fn summary_flags_identical_and_different_trees() {
        let base = LandRow {
            run: 1,
            fixture: "rust".into(),
            method: "graft".into(),
            op: LandOp::Land.name().into(),
            median_s: 0.4,
            min_s: 0.4,
            max_s: 0.4,
            samples: 1,
            tree: "aaa".into(),
            status: "ok".into(),
        };
        let same = LandRow {
            method: "worktree".into(),
            ..base.clone()
        };
        let md = summary(&[base.clone(), same], "# L\n");
        assert!(md.contains("every method produced tree `aaa`"), "{md}");
        let other = LandRow {
            method: "worktree".into(),
            tree: "bbb".into(),
            ..base.clone()
        };
        let md = summary(&[base, other], "# L\n");
        assert!(md.contains("methods disagree"), "{md}");
    }
}
