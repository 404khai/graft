//! `graft radar`: overlapping work across live grafts (ADR 0016).
//!
//! Path and symbol overlaps come from `graft-radar`, fed with each live
//! graft's changes. Behaviour checks merge two overlapping grafts in
//! scratch checkouts under `$GRAFT_HOME/roots/<root-id>/radar/` and run the
//! `[radar] test` command, confined, alone and merged; results are cached
//! by fingerprint.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, bail};
use graft_blueprint::{BLUEPRINT_FILE, RadarSpec, parse_radar, suggest_radar_test};
use graft_core::{CommitId, GraftId, GraftName, GraftState};
use graft_fs::{FsBackend, GraftSpec, ReflinkBackend};
use graft_radar::hunks::{FileHunks, GraftHunks};
use graft_radar::{FileChange, GraftChanges, Level, Overlap, overlaps};
use graft_root::Repo;
use graft_root::graft::GraftRepo;
use graft_root::graft::{LineRange, unified_diff_of};
use graft_store::registry::{self, SecondRoot};
use graft_store::{CheckOutcome, GraftRecord, Store};

use crate::grafts::{Ctx, open};
use crate::{Environment, Output};

/// Arguments for `graft radar`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent command-line flags
pub(crate) struct RadarArgs {
    /// Run the behaviour checks (speculative merges with the `[radar] test`
    /// command) for every overlapping pair before printing.
    #[arg(long)]
    check: bool,
    /// Forecast merge conflicts: replay these grafts (default: every live
    /// one) onto the target's head in memory, in the order given, and
    /// report each pair whose changes would conflict, naming the paths.
    /// Needs no `[radar] test`, and writes nothing.
    #[arg(long, conflicts_with_all = ["check", "watch"])]
    forecast: bool,
    /// The grafts to forecast, in landing order (with --forecast).
    #[arg(value_name = "GRAFT", requires = "forecast")]
    names: Vec<String>,
    /// Keep watching: print overlaps as they appear (`+`) and go (`-`),
    /// running behaviour checks in the background.
    #[arg(long)]
    watch: bool,
    /// Seconds between scans with --watch.
    #[arg(long, default_value_t = 1.0, value_name = "SECS")]
    interval: f64,
    /// List every path each live graft changes, instead of the first few
    /// with a count of the rest.
    #[arg(long, visible_alias = "verbose")]
    paths: bool,
    /// Also print the hunks each overlapping graft changes, as `graft
    /// diff` shows them, one file per overlap (text report).
    #[arg(long)]
    diff: bool,
    /// Print JSON (one object per line with --watch). `work` lists each
    /// live graft's changed paths in full, and every overlap carries each
    /// graft's hunk ranges.
    #[arg(long)]
    json: bool,
}

/// One row of the report.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub(crate) struct Row {
    pub(crate) level: Level,
    pub(crate) grafts: [String; 2],
    pub(crate) path: Option<PathBuf>,
    pub(crate) symbols: Vec<String>,
    pub(crate) detail: String,
    /// The lines each graft changes in `path`, for a path or symbol
    /// overlap; absent from rows that came from a merge or a test run,
    /// which have no single file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) hunks: Option<FileHunks>,
}

/// What one live graft would touch: its changed paths, so `graft radar`
/// answers "what is each of them doing" and not only "do any two overlap".
/// Paths are listed in full in JSON; the text report bounds them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub(crate) struct Work {
    pub(crate) name: String,
    pub(crate) base: String,
    /// How many paths it changes, even when fewer are listed.
    pub(crate) changed: usize,
    pub(crate) paths: Vec<PathBuf>,
}

/// A whole report: rows, highest level first, what each graft touches, and
/// notes.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
struct Report {
    overlaps: Vec<Row>,
    work: Vec<Work>,
    notes: Vec<String>,
    /// The Roots of this repository other than the one searched, as `graft
    /// ls` names them: grafts there can overlap these and radar cannot see
    /// them. Its own key, never folded into `overlaps` or a count of them.
    second_roots: serde_json::Value,
    /// What the report says about those Roots, as its first line; the JSON
    /// carries `second_roots` instead.
    #[serde(skip)]
    unsearched: Option<String>,
    /// The changes behind the rows, for `--diff`; not part of the JSON.
    #[serde(skip)]
    changes: Vec<GraftChanges>,
}

/// How many paths the text report lists per graft before counting the rest
/// (`--paths` lists them all).
const PATHS_SHOWN: usize = 5;

/// The `[radar]` table at `base`, and whether its command is approved.
fn radar_spec(repo: &Repo, store: &Store, base: &CommitId) -> anyhow::Result<(RadarSpec, bool)> {
    let text = repo
        .read_file_at(base, Path::new(BLUEPRINT_FILE))?
        .map(String::from_utf8)
        .transpose()
        .context("graft.toml is not valid UTF-8")?
        .unwrap_or_default();
    let spec = parse_radar(&text, BLUEPRINT_FILE)?;
    let approved = match &spec.test {
        Some(t) => store.is_trusted(&approval_hash(t))?,
        None => false,
    };
    Ok((spec, approved))
}

/// Why behaviour checks are off when `graft.toml` at `base` has no
/// `[radar] test`: which file that is and whether it exists there at all,
/// with the snippet that turns them on for the project type detected at
/// `base`.
fn no_test_note(repo: &Repo, base: &CommitId, top: &Path) -> String {
    let file = top.join(BLUEPRINT_FILE);
    let exists = repo
        .read_file_at(base, Path::new(BLUEPRINT_FILE))
        .ok()
        .flatten()
        .is_some();
    let off = if exists {
        format!(
            "behaviour checks are off: {} (base {}) has no [radar] test",
            file.display(),
            base.short(7)
        )
    } else {
        format!(
            "behaviour checks are off: there is no {} at the top of this graft's base ({}), so no [radar] test either",
            file.display(),
            base.short(7)
        )
    };
    let read = |f: &str| {
        repo.read_file_at(base, Path::new(f))
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
    };
    match suggest_radar_test(read) {
        Some(s) => format!(
            "{off}; for this {} project, add to {BLUEPRINT_FILE} and commit, then run `graft trust`:\n{}",
            s.project,
            s.snippet()
                .lines()
                .map(|l| format!("    {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        None => format!(
            "{off}; add `[radar]` with `test = \"<fast test command>\"` to {BLUEPRINT_FILE} and commit, then run `graft trust`"
        ),
    }
}

/// The trust hash of a `[radar] test` command.
pub(crate) fn approval_hash(test: &str) -> graft_core::CommandHash {
    graft_root::layer::blueprint_item_hash("radar", &format!("test `{test}`"))
}

/// A live graft and what it changed. Contents are read only when needed:
/// a scan lists paths, and reads files that another graft also changed.
struct Live {
    record: GraftRecord,
    /// Changed paths; for virtual grafts, the full changes are already
    /// here (computed from the delta, without a tree scan).
    paths: Vec<PathBuf>,
    full: Option<GraftChanges>,
}

impl Live {
    fn changes(&self, files: Vec<FileChange>) -> GraftChanges {
        GraftChanges {
            graft: self.record.name.to_string(),
            base: self.record.base_commit.to_string(),
            files,
        }
    }

    /// The changes to `only` (every path if `None`), with contents.
    fn contents(
        &mut self,
        ctx: &Ctx,
        only: Option<&BTreeSet<PathBuf>>,
    ) -> anyhow::Result<GraftChanges> {
        let keep = |p: &PathBuf| only.is_none_or(|o| o.contains(p));
        if let Some(full) = &self.full {
            let files = full
                .files
                .iter()
                .filter(|f| keep(&f.path))
                .cloned()
                .collect();
            return Ok(self.changes(files));
        }
        let repo = GraftRepo::open(&ctx.dir(&self.record))?;
        let changes = repo
            .changes_since(&self.record.base_commit)?
            .into_iter()
            .filter(|c| keep(&c.path))
            .collect();
        let files: Vec<FileChange> = repo
            .diff_of(&self.record.base_commit, changes)?
            .into_iter()
            .map(|d| FileChange {
                path: d.change.path,
                old: d.old,
                new: d.new,
            })
            .collect();
        let g = self.changes(files);
        if only.is_none() {
            self.full = Some(g.clone());
        }
        Ok(g)
    }
}

/// Every live graft's changed paths.
fn collect(ctx: &Ctx, out: &mut Output) -> anyhow::Result<Vec<Live>> {
    let root_dir = ctx.root_dir();
    let mut all = Vec::new();
    for g in ctx.located.store.grafts()? {
        // A ref graft is a view of one revision: it holds no changes, so it
        // cannot overlap anyone (ADR 0081).
        if g.state != GraftState::Live || g.is_ref() {
            continue;
        }
        let path = ctx.dir(&g);
        let found = if g.backend.is_virtual() {
            crate::virtual_grafts::diffs(
                &ctx.home,
                &ctx.located,
                &root_dir,
                &path,
                &g,
                &mut out.warnings,
            )
            .map(|diffs| {
                let files: Vec<FileChange> = diffs
                    .into_iter()
                    .map(|d| FileChange {
                        path: d.change.path,
                        old: d.old,
                        new: d.new,
                    })
                    .collect();
                (files.iter().map(|f| f.path.clone()).collect(), Some(files))
            })
        } else {
            GraftRepo::open(&path)
                .and_then(|r| r.changes_since(&g.base_commit))
                .map(|c| (c.into_iter().map(|c| c.path).collect(), None))
                .map_err(Into::into)
        };
        match found {
            Ok((paths, files)) => {
                let mut live = Live {
                    record: g,
                    paths,
                    full: None,
                };
                live.full = files.map(|f| live.changes(f));
                all.push(live);
            }
            Err(e) => out
                .warnings
                .push(format!("graft {}: cannot read its changes ({e:#})", g.name)),
        }
    }
    Ok(all)
}

/// A fingerprint of what a check runs: the command, base and changes.
fn fingerprint(test: &str, base: &str, sets: &[&GraftChanges]) -> String {
    let mut h = blake3::Hasher::new_derive_key("graft radar check v1");
    let mut field = |b: &[u8]| {
        h.update(&(b.len() as u64).to_le_bytes());
        h.update(b);
    };
    field(test.as_bytes());
    field(base.as_bytes());
    for s in sets {
        field(s.graft.as_bytes());
        let mut files: Vec<&FileChange> = s.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        for f in files {
            field(&graft_core::path_to_bytes(&f.path));
            match &f.new {
                Some(n) => field(n),
                None => field(b"\0deleted"),
            }
        }
    }
    h.finalize().to_hex().to_string()
}

/// Writes `changes` (one graft, or two merged) over a checkout of their
/// base. `Err` with the conflicting paths if a three-way merge fails.
fn apply_changes(dir: &Path, sets: &[&GraftChanges]) -> anyhow::Result<Result<(), Vec<PathBuf>>> {
    let mut merged: BTreeMap<&PathBuf, Vec<&FileChange>> = BTreeMap::new();
    for s in sets {
        for f in &s.files {
            merged.entry(&f.path).or_default().push(f);
        }
    }
    let mut conflicts = Vec::new();
    for (path, versions) in merged {
        let target = dir.join(path);
        let content = match versions.as_slice() {
            [one] => one.new.clone(),
            [a, b] if a.new == b.new => a.new.clone(),
            [a, b] => {
                let merged = three_way(dir, a.old.as_deref(), a.new.as_deref(), b.new.as_deref())?;
                if merged.is_none() {
                    conflicts.push(path.clone());
                    continue;
                }
                merged
            }
            _ => bail!("{} changed by more than two grafts", path.display()),
        };
        match content {
            Some(bytes) => {
                if let Some(p) = target.parent() {
                    std::fs::create_dir_all(p)
                        .with_context(|| format!("creating {}", p.display()))?;
                }
                std::fs::write(&target, bytes)
                    .with_context(|| format!("writing {}", target.display()))?;
            }
            None => match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("removing {}", target.display())),
            },
        }
    }
    Ok(if conflicts.is_empty() {
        Ok(())
    } else {
        Err(conflicts)
    })
}

/// `git merge-file` of `ours` and `theirs` against `base`; `None` on a
/// conflict, or when one side deleted the file and the other changed it.
fn three_way(
    scratch: &Path,
    base: Option<&[u8]>,
    ours: Option<&[u8]>,
    theirs: Option<&[u8]>,
) -> anyhow::Result<Option<Vec<u8>>> {
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Ok(None);
    };
    let tmp = scratch.join(format!(".graft-merge-{}", GraftId::random()?));
    std::fs::create_dir(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
    let files = [
        ("ours", ours),
        ("base", base.unwrap_or_default()),
        ("theirs", theirs),
    ];
    for (n, c) in files {
        std::fs::write(tmp.join(n), c)?;
    }
    let out = Command::new("git")
        .args(["merge-file", "-p", "ours", "base", "theirs"])
        .current_dir(&tmp)
        .output()
        .context("running git merge-file");
    std::fs::remove_dir_all(&tmp).with_context(|| format!("removing {}", tmp.display()))?;
    let out = out?;
    match out.status.code() {
        Some(0) => Ok(Some(out.stdout)),
        Some(n) if n > 0 => Ok(None),
        _ => bail!(
            "git merge-file failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

/// Runs one check: a scratch checkout of `base` with `sets` applied, then
/// the test command, confined, with a timeout.
fn run_check(
    ctx: &Ctx,
    base: &CommitId,
    sets: &[&GraftChanges],
    spec: &RadarSpec,
    test: &str,
) -> anyhow::Result<(CheckOutcome, String)> {
    let radar_dir = ctx.root_dir().join("radar");
    let backend = ReflinkBackend::new(radar_dir);
    let id = GraftId::random()?;
    let name: GraftName = format!("check-{}", &id.to_string()[..12]).parse()?;
    let created = backend.create(
        &ctx.located.repo,
        &GraftSpec {
            id,
            name: &name,
            base,
            read_only: false,
        },
    )?;
    let result = (|| {
        let dir = created.path.clone();
        let planned = crate::layers::Commands::new(&ctx.located.repo, base, &ctx.root_dir())
            .and_then(|commands| {
                crate::layers::plan(
                    &ctx.located.repo,
                    &ctx.located.store,
                    &ctx.layers,
                    base,
                    None,
                    None,
                    &[],
                    &commands,
                )
            });
        if let Ok(planned) = planned {
            crate::layers::link_ready(&planned, &ctx.layers, &dir)?;
        }
        if let Err(conflicts) = apply_changes(&dir, sets)? {
            let list: Vec<String> = conflicts.iter().map(|p| p.display().to_string()).collect();
            return Ok((CheckOutcome::Conflict, list.join("\n")));
        }
        let (status, tail) = crate::run::run_scratch(
            &dir,
            &ctx.root_dir().join("tmp"),
            crate::shell::resolve("[radar] shell", spec.shell.as_deref())?.program(),
            test,
            &[("GRAFT_RADAR", "1")],
            Duration::from_secs(spec.timeout_secs),
        )?;
        Ok(match status {
            Some(s) if s.success() => (CheckOutcome::Pass, tail),
            Some(_) => (CheckOutcome::Fail, tail),
            None => (CheckOutcome::Timeout, tail),
        })
    })();
    backend.prune(&name, id)?;
    result
}

/// A cached check, or a fresh one if `run` (recorded either way).
fn check(
    ctx: &mut Ctx,
    base: &CommitId,
    sets: &[&GraftChanges],
    spec: &RadarSpec,
    test: &str,
    run: bool,
) -> anyhow::Result<Option<(CheckOutcome, String)>> {
    let fp = fingerprint(test, base.as_str(), sets);
    if let Some(c) = ctx.located.store.radar_check(&fp)? {
        return Ok(Some((c.outcome, c.output)));
    }
    if !run {
        return Ok(None);
    }
    let (outcome, output) = run_check(ctx, base, sets, spec, test)
        .unwrap_or_else(|e| (CheckOutcome::Error, format!("{e:#}")));
    ctx.located
        .store
        .record_radar_check(&fp, outcome, &output)?;
    Ok(Some((outcome, output)))
}

fn last_line(s: &str) -> &str {
    s.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

/// Every live graft, and the changes (with contents) of files more than
/// one of them changed.
fn scan(ctx: &Ctx, out: &mut Output) -> anyhow::Result<(Vec<Live>, Vec<GraftChanges>)> {
    let mut live = collect(ctx, out)?;
    let mut seen: BTreeMap<&PathBuf, usize> = BTreeMap::new();
    for l in &live {
        for p in &l.paths {
            *seen.entry(p).or_default() += 1;
        }
    }
    let shared: BTreeSet<PathBuf> = seen
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(p, _)| p.clone())
        .collect();
    let mut changes = Vec::new();
    for l in &mut live {
        if l.paths.iter().any(|p| shared.contains(p)) {
            changes.push(l.contents(ctx, Some(&shared))?);
        }
    }
    Ok((live, changes))
}

/// The behaviour-level rows for one overlapping pair with a common base.
/// `true` if a check it needs has not run yet.
#[allow(clippy::too_many_arguments)] // one call site; a struct would only rename them
fn behaviour_rows(
    ctx: &mut Ctx,
    base: &CommitId,
    [a, b]: [&GraftChanges; 2],
    pair: &[String; 2],
    spec: &RadarSpec,
    test: &str,
    run: bool,
    rows: &mut Vec<Row>,
    notes: &mut Vec<String>,
) -> anyhow::Result<bool> {
    let merged = check(ctx, base, &[a, b], spec, test, run)?;
    match merged {
        None => return Ok(true),
        Some((CheckOutcome::Conflict, files)) => {
            for f in files.lines() {
                rows.push(Row {
                    level: Level::Conflict,
                    grafts: pair.clone(),
                    path: Some(PathBuf::from(f)),
                    symbols: Vec::new(),
                    detail: "three-way merge conflicts".to_owned(),
                    hunks: None,
                });
            }
        }
        Some((CheckOutcome::Fail | CheckOutcome::Timeout, output)) => {
            let alone_a = check(ctx, base, &[a], spec, test, run)?;
            let alone_b = check(ctx, base, &[b], spec, test, run)?;
            match (alone_a, alone_b) {
                (Some((CheckOutcome::Pass, _)), Some((CheckOutcome::Pass, _))) => {
                    rows.push(Row {
                        level: Level::Behaviour,
                        grafts: pair.clone(),
                        path: None,
                        symbols: Vec::new(),
                        detail: format!(
                            "`{test}` fails merged, passes alone: {}",
                            last_line(&output)
                        ),
                        hunks: None,
                    });
                }
                (None, _) | (_, None) => return Ok(true),
                _ => notes.push(format!(
                    "{} + {}: `{test}` already fails in one of them alone",
                    pair[0], pair[1]
                )),
            }
        }
        Some((CheckOutcome::Error, why)) => {
            notes.push(format!(
                "{} + {}: behaviour check failed to run: {why}",
                pair[0], pair[1]
            ));
        }
        Some((CheckOutcome::Pass, _)) => {}
    }
    Ok(false)
}

/// The Roots of this repository that radar did not search, because it
/// searches one Root: any registered for the same repository (ADR 0074).
/// None when this Root holds no graft, since nothing here can collide.
pub(crate) fn unsearched_roots(ctx: &Ctx) -> anyhow::Result<Vec<SecondRoot>> {
    let holds = ctx
        .located
        .store
        .grafts()?
        .iter()
        .any(|g| g.state != GraftState::Pruned);
    if !holds {
        return Ok(Vec::new());
    }
    Ok(registry::second_roots(
        &ctx.home,
        &ctx.located.repo,
        ctx.located.record.id,
    )?)
}

/// What radar says about the Roots it did not search: which they are, and
/// that a graft there can collide with these unseen. `what` is the command
/// whose answer this narrows, in its `--help` spelling (`radar`,
/// `radar --forecast`).
pub(crate) fn unsearched_warning(second: &[SecondRoot], what: &str) -> String {
    let mut text = format!(
        "{} on this machine and `graft {what}` did not search {}: ",
        crate::grafts::plural(
            second.len(),
            "other Root of this repository is registered",
            "other Roots of this repository are registered"
        ),
        if second.len() == 1 { "it" } else { "them" }
    );
    let listed: Vec<String> = second
        .iter()
        .map(|s| {
            format!(
                "{} ({}, {})",
                s.record.id,
                s.record.path.display(),
                s.why.as_str()
            )
        })
        .collect();
    let _ = write!(
        text,
        "{}; a graft there can collide with these and {what} cannot see it",
        listed.join("; ")
    );
    text
}

/// Builds the report; runs behaviour checks that are not cached if `run`.
fn report(ctx: &mut Ctx, run: bool, out: &mut Output) -> anyhow::Result<Report> {
    let (mut live, changes) = scan(ctx, out)?;
    let found = overlaps(&changes);
    let mut rows: Vec<Row> = found
        .iter()
        .map(|o: &Overlap| Row {
            level: o.level,
            grafts: o.grafts.clone(),
            path: Some(o.path.clone()),
            symbols: o.symbols.clone(),
            detail: detail_text(&o.symbols, &o.hunks, false),
            hunks: Some(o.hunks.clone()),
        })
        .collect();
    let mut notes = Vec::new();
    let pairs: BTreeSet<[String; 2]> = found.iter().map(|o| o.grafts.clone()).collect();
    let index: BTreeMap<String, usize> = live
        .iter()
        .enumerate()
        .map(|(i, l)| (l.record.name.to_string(), i))
        .collect();
    let mut pending = 0;
    for pair in &pairs {
        let (ia, ib) = (index[&pair[0]], index[&pair[1]]);
        if live[ia].record.base_commit != live[ib].record.base_commit {
            notes.push(format!(
                "{} + {}: different bases, so no behaviour check",
                pair[0], pair[1]
            ));
            continue;
        }
        let base = live[ia].record.base_commit.clone();
        let (spec, approved) = radar_spec(&ctx.located.repo, &ctx.located.store, &base)?;
        let Some(test) = spec.test.clone() else {
            notes.push(no_test_note(
                &ctx.located.repo,
                &base,
                &ctx.located.record.path,
            ));
            continue;
        };
        if !approved {
            notes.push(format!(
                "behaviour checks are off: the radar test `{test}` is not approved (graft trust)"
            ));
            continue;
        }
        let a = live[ia].contents(ctx, None)?;
        let b = live[ib].contents(ctx, None)?;
        if behaviour_rows(
            ctx,
            &base,
            [&a, &b],
            pair,
            &spec,
            &test,
            run,
            &mut rows,
            &mut notes,
        )? {
            pending += 1;
        }
    }
    if pending > 0 {
        notes.push(format!(
            "{pending} behaviour check(s) not run yet; use `graft radar --check`"
        ));
    }
    notes.dedup();
    rows.sort_by(|x, y| y.level.cmp(&x.level).then_with(|| x.cmp(y)));
    let mut work: Vec<Work> = live
        .iter()
        .map(|l| {
            let mut paths = l.paths.clone();
            paths.sort();
            paths.dedup();
            Work {
                name: l.record.name.to_string(),
                base: l.record.base_commit.to_string(),
                changed: paths.len(),
                paths,
            }
        })
        .collect();
    work.sort();
    let second = unsearched_roots(ctx)?;
    Ok(Report {
        overlaps: rows,
        work,
        notes,
        second_roots: crate::root::second_roots_json(&second),
        unsearched: (!second.is_empty()).then(|| unsearched_warning(&second, "radar")),
        changes,
    })
}

/// How many hunk ranges the table shows per graft before counting the rest
/// (`--diff` and `--json` carry them all).
const RANGES_SHOWN: usize = 3;

/// A hunk as the table shows it: `247`, `14–16`, or `ins 247` for lines
/// inserted before base line 247.
fn range_text(range: LineRange) -> String {
    if range.inserts() {
        format!("ins {}", range.start)
    } else if range.start == range.end {
        range.start.to_string()
    } else {
        format!("{}–{}", range.start, range.end)
    }
}

/// One graft's side of an overlap: `no-orbs 2 (14–16, 247–250)`, `no-orbs
/// added`, or just the name for a binary file.
fn graft_hunks_text(h: &GraftHunks, full: bool) -> String {
    if h.binary {
        return h.graft.clone();
    }
    if h.added {
        return format!("{} added", h.graft);
    }
    if h.deleted {
        return format!("{} deleted", h.graft);
    }
    let shown = if full { h.ranges.len() } else { RANGES_SHOWN };
    let listed: Vec<String> = h.ranges[..shown.min(h.ranges.len())]
        .iter()
        .copied()
        .map(range_text)
        .collect();
    let mut text = format!("{} {} ({})", h.graft, h.count, listed.join(", "));
    if listed.is_empty() {
        text = format!("{} 0 hunks", h.graft);
    }
    let more = h.count.saturating_sub(listed.len());
    if more > 0 {
        let _ = write!(text, " (+{more} more)");
    }
    text
}

/// What the DETAIL column says about an overlap: the symbols both changed,
/// then each graft's hunks and whether they meet, so `disjoint` and
/// `overlaps` are read from radar alone.
fn detail_text(symbols: &[String], hunks: &FileHunks, full: bool) -> String {
    let mut parts = Vec::new();
    if !symbols.is_empty() {
        parts.push(symbols.join(", "));
    }
    let sides: Vec<String> = hunks
        .grafts
        .iter()
        .map(|h| graft_hunks_text(h, full))
        .collect();
    parts.push(format!("{}: {}", hunks.verdict.as_str(), sides.join("; ")));
    parts.join("; ")
}

pub(crate) fn row_text(r: &Row) -> String {
    row_text_bounded(r, false)
}

/// [`row_text`], with every hunk range rather than the first few.
fn row_text_bounded(r: &Row, full: bool) -> String {
    let path = r
        .path
        .as_ref()
        .map_or("—".to_owned(), |p| p.display().to_string());
    let detail = match &r.hunks {
        Some(hunks) => detail_text(&r.symbols, hunks, full),
        None => r.detail.clone(),
    };
    format!(
        "{:<10} {:<30} {:<30} {}",
        r.level.as_str(),
        format!("{} + {}", r.grafts[0], r.grafts[1]),
        path,
        detail
    )
    .trim_end()
    .to_owned()
}

/// What each live graft touches, one row per graft: its changed paths, or
/// the first [`PATHS_SHOWN`] and a count of the rest unless `all`.
fn work_text(work: &[Work], all: bool) -> String {
    let mut s = String::new();
    if work.is_empty() {
        return s;
    }
    let names = work
        .iter()
        .map(|w| w.name.chars().count())
        .max()
        .unwrap_or(0)
        .max("GRAFT".len());
    let counts = work
        .iter()
        .map(|w| w.changed.to_string().len())
        .max()
        .unwrap_or(0)
        .max("CHANGED".len());
    let _ = writeln!(s, "{:<names$}  {:>counts$}  TOUCHES", "GRAFT", "CHANGED");
    let indent = " ".repeat(names + 2 + counts + 2);
    for w in work {
        if w.paths.is_empty() {
            let _ = writeln!(
                s,
                "{:<names$}  {:>counts$}  nothing changed",
                w.name, w.changed
            );
            continue;
        }
        let shown = if all { w.paths.len() } else { PATHS_SHOWN };
        let listed: Vec<String> = w.paths[..shown.min(w.paths.len())]
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let more = w.changed.saturating_sub(listed.len());
        let mut first = format!("{:<names$}  {:>counts$}  {}", w.name, w.changed, listed[0]);
        if more > 0 {
            let _ = write!(
                first,
                " (+{more} more; `graft radar --paths` lists every path)"
            );
        }
        let _ = writeln!(s, "{first}");
        for path in &listed[1..] {
            let _ = writeln!(s, "{indent}{path}");
        }
    }
    s
}

fn print_report(r: &Report, json: bool, all_paths: bool, diff: bool) -> anyhow::Result<String> {
    if json {
        return Ok(serde_json::to_string(r)? + "\n");
    }
    let mut s = String::new();
    if let Some(warning) = &r.unsearched {
        let _ = writeln!(s, "warning: {warning}");
    }
    if r.overlaps.is_empty() {
        s.push_str("No overlaps between live grafts of this Root.\n");
    } else {
        let _ = writeln!(s, "{:<10} {:<30} {:<30} DETAIL", "LEVEL", "GRAFTS", "PATH");
        for row in &r.overlaps {
            let _ = writeln!(s, "{}", row_text_bounded(row, diff));
        }
    }
    if diff {
        s.push_str(&hunk_diffs(r));
    }
    if !r.work.is_empty() {
        if !r.overlaps.is_empty() {
            s.push('\n');
        }
        s.push_str(&work_text(&r.work, all_paths));
    }
    for n in &r.notes {
        let _ = writeln!(s, "note: {n}");
    }
    Ok(s)
}

/// The hunks behind `--diff`: each overlapping graft's change to the
/// shared file, in the format `graft diff` prints.
fn hunk_diffs(r: &Report) -> String {
    let contents: BTreeMap<(&str, &PathBuf), &FileChange> = r
        .changes
        .iter()
        .flat_map(|g| g.files.iter().map(move |f| (g.graft.as_str(), &f.path, f)))
        .map(|(graft, path, file)| ((graft, path), file))
        .collect();
    let mut blocks: BTreeMap<&PathBuf, Vec<&str>> = BTreeMap::new();
    for row in &r.overlaps {
        let (Some(path), Some(_)) = (&row.path, &row.hunks) else {
            continue;
        };
        let grafts = blocks.entry(path).or_default();
        for graft in &row.grafts {
            if !grafts.contains(&graft.as_str()) {
                grafts.push(graft.as_str());
            }
        }
    }
    if blocks.is_empty() {
        return String::new();
    }
    let mut s = String::from("\nhunks, as `graft diff` shows them:\n");
    for (path, grafts) in blocks {
        let _ = writeln!(s, "\n{}:", path.display());
        for graft in grafts {
            let Some(file) = contents.get(&(graft, path)) else {
                continue;
            };
            let _ = writeln!(s, "  {graft}:");
            for line in unified_diff_of(path, file.old.as_deref(), file.new.as_deref()).lines() {
                let _ = writeln!(s, "    {line}");
            }
        }
    }
    s
}

/// Radar's overlaps that involve any of `names`, for `graft integrate` to
/// flag before landing: path and symbol overlaps, and behaviour check
/// results already recorded (none are run here). As JSON rows and as
/// one line each.
pub(crate) fn overlaps_involving(
    ctx: &mut Ctx,
    names: &[String],
    out: &mut Output,
) -> anyhow::Result<(Vec<serde_json::Value>, Vec<String>)> {
    let r = report(ctx, false, out)?;
    let rows: Vec<&Row> = r
        .overlaps
        .iter()
        .filter(|row| row.grafts.iter().any(|g| names.contains(g)))
        .collect();
    let json = rows
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()?;
    let lines = rows
        .iter()
        .map(|row| {
            let at = row
                .path
                .as_ref()
                .map(|p| format!(" in {}", p.display()))
                .unwrap_or_default();
            let what = if row.detail.is_empty() {
                String::new()
            } else {
                format!(" ({})", row.detail)
            };
            format!(
                "radar: {} and {} overlap at {} level{at}{what}",
                row.grafts[0],
                row.grafts[1],
                row.level.as_str()
            )
        })
        .collect();
    Ok((json, lines))
}

/// `graft radar`.
pub(crate) fn radar(args: &RadarArgs, env: &Environment) -> anyhow::Result<Output> {
    let mut ctx = open(env)?;
    let mut out = Output::default();
    if args.forecast {
        crate::forecast::run(&mut ctx, &args.names, args.json, &mut out)?;
        return Ok(out);
    }
    if !args.watch {
        let r = report(&mut ctx, args.check, &mut out)?;
        out.stdout = print_report(&r, args.json, args.paths, args.diff)?;
        return Ok(out);
    }
    watch(args, env, &mut ctx)
}

/// `graft radar --watch`: prints rows as they appear and go. Behaviour
/// checks run on a second thread, whose results the next scan picks up.
fn watch(args: &RadarArgs, env: &Environment, ctx: &mut Ctx) -> anyhow::Result<Output> {
    let interval = Duration::from_secs_f64(args.interval.max(0.1));
    let home = env.require_home()?.clone();
    let cwd = std::path::absolute(env.start())?;
    let mut checker: Option<std::thread::JoinHandle<()>> = None;
    let mut shown: BTreeSet<Row> = BTreeSet::new();
    let mut notes_shown: BTreeSet<String> = BTreeSet::new();
    let mut warned = false;
    loop {
        let mut scratch = Output::default();
        let r = report(ctx, false, &mut scratch)?;
        let now: BTreeSet<Row> = r.overlaps.iter().cloned().collect();
        let mut lines = String::new();
        if !args.json
            && !warned
            && let Some(warning) = &r.unsearched
        {
            let _ = writeln!(lines, "warning: {warning}");
            warned = true;
        }
        for row in now.difference(&shown) {
            if args.json {
                let _ = writeln!(
                    lines,
                    "{}",
                    serde_json::json!({"event": "added", "overlap": row})
                );
            } else {
                let _ = writeln!(lines, "+ {}", row_text(row));
            }
        }
        for row in shown.difference(&now) {
            if args.json {
                let _ = writeln!(
                    lines,
                    "{}",
                    serde_json::json!({"event": "removed", "overlap": row})
                );
            } else {
                let _ = writeln!(lines, "- {}", row_text(row));
            }
        }
        for n in r.notes.iter().filter(|n| !notes_shown.contains(*n)) {
            if !args.json {
                let _ = writeln!(lines, "note: {n}");
            }
        }
        notes_shown = r.notes.iter().cloned().collect();
        if !lines.is_empty() {
            crate::write_stdout(lines.as_bytes())?;
        }
        shown = now;
        // Start the pending behaviour checks in the background.
        if checker
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
            && r.notes.iter().any(|n| n.contains("not run yet"))
        {
            let (home, cwd) = (home.clone(), cwd.clone());
            checker = Some(std::thread::spawn(move || {
                let run = || -> anyhow::Result<()> {
                    let located = graft_store::registry::locate(&home, &cwd)?;
                    crate::schema_note::migrated(&located.store);
                    let root_dir = home.root_dir(&located.record.id);
                    let mut c = Ctx {
                        backend: ReflinkBackend::new(root_dir.join("mounts")),
                        layers: graft_root::layer::LayerCache::new(root_dir.join("layers")),
                        home,
                        located,
                    };
                    report(&mut c, true, &mut Output::default())?;
                    Ok(())
                };
                if let Err(e) = run() {
                    tracing::warn!(error = %format!("{e:#}"), "radar behaviour checks failed");
                }
            }));
        }
        std::thread::sleep(interval);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn changes(name: &str, files: &[(&str, &str)]) -> GraftChanges {
        GraftChanges {
            graft: name.into(),
            base: "b".into(),
            files: files
                .iter()
                .map(|(p, c)| FileChange {
                    path: (*p).into(),
                    old: Some(b"one\ntwo\nthree\n".to_vec()),
                    new: Some(c.as_bytes().to_vec()),
                })
                .collect(),
        }
    }

    #[test]
    fn merges_disjoint_edits_and_reports_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let a = changes("a", &[("f", "ONE\ntwo\nthree\n"), ("only-a", "x")]);
        let b = changes("b", &[("f", "one\ntwo\nTHREE\n")]);
        apply_changes(dir.path(), &[&a, &b]).unwrap().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("f")).unwrap(),
            "ONE\ntwo\nTHREE\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("only-a")).unwrap(),
            "x"
        );
        let c = changes("c", &[("f", "uno\ntwo\nthree\n")]);
        let conflicts = apply_changes(dir.path(), &[&a, &c]).unwrap().unwrap_err();
        assert_eq!(conflicts, [PathBuf::from("f")]);
    }

    #[test]
    fn fingerprints_follow_content() {
        let a = changes("a", &[("f", "x")]);
        let b = changes("a", &[("f", "y")]);
        assert_ne!(fingerprint("t", "b", &[&a]), fingerprint("t", "b", &[&b]));
        assert_ne!(fingerprint("t", "b", &[&a]), fingerprint("u", "b", &[&a]));
        assert_eq!(
            fingerprint("t", "b", &[&a]),
            fingerprint("t", "b", &[&a.clone()])
        );
    }
}
