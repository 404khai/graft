//! `graft-bench`: the end-to-end benchmark harness (AGENTS.md Phase 4).
//!
//! For each fixture, method (`graft`, `worktree`, `clone`) and agent count,
//! it creates that many workspaces one after another and measures:
//!
//! - **create**: time for the workspace command alone;
//! - **ready**: create + install (`npm ci`, where the method needs one) +
//!   a passing `npm test`: when an agent could start work;
//! - **disk added**: the drop in the filesystem's free space with every
//!   workspace present (so reflinks, hardlinks and the layer cache are
//!   counted as they really are);
//! - **prune**: time to remove one workspace.
//!
//! Every cell is repeated `--runs` times and the summary reports the median
//! and the spread. Cells that would not fit in the free space are skipped and
//! reported, never attempted.
//!
//! `graft-bench workloads` then measures what an agent does *inside* a
//! workspace (build, test, git, search, walk, writes; see [`workloads`]),
//! and `graft-bench gate` compares every graft method with the worktree
//! baseline on everything recorded (see [`gate`]). Run it all through
//! `bench/run.sh`.

#![forbid(unsafe_code)]
// A command-line tool: progress goes to stderr, nothing else prints.
#![allow(clippy::print_stderr)]

mod export;
mod fixture;
mod gate;
mod landing;
mod methods;
mod metrics;
mod report;
mod workloads;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};

use crate::fixture::Kind;
use crate::methods::{CloneMethod, GraftMethod, Method, SharedCloneMethod, WorktreeMethod};
use crate::report::{CSV_HEADER, Metrics, Row};

/// A command with git isolated from the user's configuration.
pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>, dir: &Path) -> Command {
    let mut c = Command::new(program);
    c.current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "graft-bench")
        .env("GIT_AUTHOR_EMAIL", "bench@graft.invalid")
        .env("GIT_COMMITTER_NAME", "graft-bench")
        .env("GIT_COMMITTER_EMAIL", "bench@graft.invalid");
    c
}

#[derive(Debug, Parser)]
#[command(name = "graft-bench", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Run the benchmark matrix and write results.csv and summary.md.
    Run(RunArgs),
    /// Generate one fixture repository under `dir` and print its path.
    Fixture {
        /// The fixture: small, medium or large.
        name: String,
        /// Where to put it.
        dir: PathBuf,
    },
    /// Regenerate summary.md and workloads.md from existing CSVs.
    Summarize {
        /// The results directory (containing results.csv and header.md).
        dir: PathBuf,
    },
    /// Measure workloads inside one workspace per method, and write
    /// workloads.csv and workloads.md.
    Workloads(WorkloadArgs),
    /// Measure the landing path: materialize --branch --push and integrate
    /// against git commit/push and merge in a worktree.
    Landing(LandArgs),
    /// Write `<date>-<label>.json` and `<date>-<label>.md` for a results
    /// directory.
    Export {
        /// The results directory (results.csv, workloads.csv, landing.csv).
        dir: PathBuf,
        /// The date to name the export by, YYYY-MM-DD.
        #[arg(long)]
        date: String,
    },
    /// Compare every graft method with the worktree baseline and write
    /// gate.md. Exits non-zero if the default method does not beat it on
    /// every value, or any graft method loses on one.
    Gate {
        /// The results directory (results.csv and/or workloads.csv).
        dir: PathBuf,
        /// The method of this platform's default backend.
        #[arg(long, default_value = "graft")]
        default: String,
    },
}

#[derive(Debug, Clone, clap::Args)]
struct WorkloadArgs {
    /// The `graft` binary to measure.
    #[arg(long)]
    graft: PathBuf,
    /// Scratch directory for fixtures and workspaces, on the filesystem
    /// being measured.
    #[arg(long)]
    work: PathBuf,
    /// Where to write workloads.csv and workloads.md.
    #[arg(long)]
    out: PathBuf,
    /// Fixtures to run.
    #[arg(long, value_delimiter = ',', default_value = "medium")]
    fixtures: Vec<String>,
    /// Methods to compare (`clone` behaves like `worktree` inside, so it is
    /// not run by default).
    #[arg(long, value_delimiter = ',', default_value = "graft,worktree")]
    methods: Vec<String>,
    /// Filesystem backends for the `graft` method, as for `run`.
    #[arg(long, value_delimiter = ',', default_value = "reflink")]
    backends: Vec<String>,
    /// Workloads to run (default: all).
    #[arg(long, value_delimiter = ',')]
    workloads: Vec<String>,
    /// Fresh workspaces per method, each running every workload.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Timed samples per workload per run, after one discarded warm-up.
    #[arg(long, default_value_t = 5)]
    samples: usize,
    /// Short description of the machine for the summary header.
    #[arg(long, default_value = "")]
    machine: String,
}

#[derive(Debug, Clone, clap::Args)]
struct LandArgs {
    /// The `graft` binary to measure.
    #[arg(long)]
    graft: PathBuf,
    /// Scratch directory for fixtures and workspaces, on the filesystem
    /// being measured.
    #[arg(long)]
    work: PathBuf,
    /// Where to write landing.csv and landing.md.
    #[arg(long)]
    out: PathBuf,
    /// Fixtures to run.
    #[arg(long, value_delimiter = ',', default_value = "small,rust,tree-10k")]
    fixtures: Vec<String>,
    /// Methods to compare: `graft` (reflink), `graft-fuse` (virtual),
    /// `worktree`, `clone-shared`.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "graft,worktree,clone-shared"
    )]
    methods: Vec<String>,
    /// Times to repeat each method.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Short description of the machine for the header.
    #[arg(long, default_value = "")]
    machine: String,
}

#[derive(Debug, Clone, clap::Args)]
struct RunArgs {
    /// The `graft` binary to measure.
    #[arg(long)]
    graft: PathBuf,
    /// Scratch directory for fixtures and workspaces. Its filesystem is the
    /// one measured; use a dedicated, quiet volume.
    #[arg(long)]
    work: PathBuf,
    /// Where to write results.csv and summary.md.
    #[arg(long)]
    out: PathBuf,
    /// Fixtures to run.
    #[arg(long, value_delimiter = ',', default_value = "small,medium,large")]
    fixtures: Vec<String>,
    /// Agent counts.
    #[arg(long, value_delimiter = ',', default_value = "1,4,8,16")]
    agents: Vec<usize>,
    /// Methods to compare.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "graft,worktree,clone,clone-shared"
    )]
    methods: Vec<String>,
    /// Filesystem backends for the `graft` method. `fuse` (Linux) and `nfs`
    /// (macOS) add `graft-fuse` and `graft-nfs` methods alongside `graft`
    /// (reflink).
    #[arg(long, value_delimiter = ',', default_value = "reflink")]
    backends: Vec<String>,
    /// Times to repeat the whole matrix.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Free space to leave untouched, in GiB. Cells needing more are skipped.
    #[arg(long, default_value_t = 2)]
    margin_gib: u64,
    /// Skip the discarded warm-up cell (one agent per fixture and method)
    /// that runs before the first measured run.
    #[arg(long)]
    no_warmup: bool,
    /// Short description of the machine for the summary header.
    #[arg(long, default_value = "")]
    machine: String,
}

fn secs(d: Duration) -> f64 {
    d.as_secs_f64()
}

pub(crate) fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        f64::midpoint(v[n / 2 - 1], v[n / 2])
    }
}

/// The median of counts, without going through `f64`.
pub(crate) fn median_u64(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    if v.is_empty() {
        return 0;
    }
    if v.len() % 2 == 1 {
        v[v.len() / 2]
    } else {
        // Mean of the two middle values; counts of entries are far below
        // u64::MAX, so the sum cannot overflow in practice.
        v[v.len() / 2 - 1].midpoint(v[v.len() / 2])
    }
}

/// The `p`th percentile (nearest rank), as a percentage between 0 and 100.
pub(crate) fn percentile(mut v: Vec<f64>, p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let rank = ((p / 100.0) * v.len() as f64).ceil() as usize;
    let index = rank.saturating_sub(1).min(v.len() - 1);
    v[index]
}

fn sync() {
    let _ = Command::new("sync").status();
    // Let deferred filesystem accounting (APFS) catch up before reading
    // free space. Not part of any timed section.
    std::thread::sleep(Duration::from_millis(500));
}

fn run_ok(cmd: &mut Command, what: &str) -> anyhow::Result<()> {
    let out = cmd.output().with_context(|| format!("running {what}"))?;
    if !out.status.success() {
        bail!(
            "{what} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Allocated bytes of the checked-out tree (excluding `.git`).
fn checkout_bytes(dir: &Path) -> anyhow::Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let meta = entry.metadata()?;
        total += if meta.is_dir() {
            checkout_bytes(&entry.path())?
        } else {
            #[cfg(unix)]
            {
                std::os::unix::fs::MetadataExt::blocks(&meta) * 512
            }
            #[cfg(not(unix))]
            meta.len()
        };
    }
    Ok(total)
}

/// Rough upper bound on what a cell needs, so it can be skipped instead of
/// filling the disk.
fn estimate(
    method: &str,
    agents: usize,
    spec: &fixture::Spec,
    checkout: u64,
    reflinks: bool,
) -> u64 {
    const BLOCK: u64 = 4096;
    let n = agents as u64;
    let node_modules = (spec.deps * spec.dep_files) as u64 * BLOCK * 2;
    let index = spec.modules as u64 * 128;
    match method {
        "graft" if reflinks => n * (index + (1 << 20)) + node_modules,
        // Virtual grafts store nothing but metadata; layers are served from
        // the cache.
        "graft-fuse" | "graft-nfs" => n * (1 << 20) + node_modules,
        _ => n * (checkout + node_modules + index) + node_modules,
    }
}

/// Timed creations each cell collects at least: a single sample on a
/// desktop is mostly noise. A cell with fewer agents is repeated (all
/// workspaces pruned and the method reset in between) until it has this
/// many.
const MIN_SAMPLES: usize = 5;

/// One pass of a cell: N workspaces created, tested, measured, pruned.
struct Pass {
    creates: Vec<f64>,
    readies: Vec<f64>,
    disk: i64,
    inodes: Option<i64>,
    entries: u64,
    prunes: Vec<f64>,
}

fn one_pass(
    method: &mut dyn Method,
    agents: usize,
    work_fs: &Path,
    spec: &fixture::Spec,
) -> anyhow::Result<Pass> {
    sync();
    let before = metrics::volume(work_fs)?;
    let mut pass = Pass {
        creates: Vec::with_capacity(agents),
        readies: Vec::with_capacity(agents),
        disk: 0,
        inodes: None,
        entries: 0,
        prunes: Vec::with_capacity(agents),
    };
    let mut paths = Vec::with_capacity(agents);
    for i in 0..agents {
        let t0 = Instant::now();
        let path = method.create(i)?;
        pass.creates.push(secs(t0.elapsed()));
        if method.needs_install() && spec.kind == Kind::Node {
            run_ok(
                command("npm", &path).args([
                    "ci",
                    "--offline",
                    "--no-audit",
                    "--no-fund",
                    "--ignore-scripts",
                ]),
                "npm ci",
            )?;
        }
        let argv = spec.test_argv();
        run_ok(command(argv[0], &path).args(&argv[1..]), &argv.join(" "))?;
        pass.readies.push(secs(t0.elapsed()));
        paths.push(path);
    }
    sync();
    let after = metrics::volume(work_fs)?;
    pass.disk = i64::try_from(before.free_bytes).unwrap_or(i64::MAX)
        - i64::try_from(after.free_bytes).unwrap_or(i64::MAX);
    pass.inodes = match (before.used_inodes, after.used_inodes) {
        (Some(a), Some(b)) => i64::try_from(b)
            .ok()
            .zip(i64::try_from(a).ok())
            .map(|(b, a)| b - a),
        _ => None,
    };
    let mut counted: Vec<PathBuf> = paths.clone();
    counted.extend(method.state_paths());
    pass.entries = metrics::count_entries_union(&counted)?;
    for (i, path) in paths.iter().enumerate() {
        let t0 = Instant::now();
        method.prune(i, path)?;
        pass.prunes.push(secs(t0.elapsed()));
    }
    method.reset()?;
    Ok(pass)
}

fn measure(
    method: &mut dyn Method,
    agents: usize,
    work_fs: &Path,
    spec: &fixture::Spec,
) -> anyhow::Result<Metrics> {
    let passes = MIN_SAMPLES.div_ceil(agents).max(1);
    let mut all = Vec::with_capacity(passes);
    for _ in 0..passes {
        all.push(one_pass(method, agents, work_fs, spec)?);
    }
    // Peak RSS on its own creation, unwrapped from the timed samples: the
    // measuring wrapper's own process would otherwise inflate small cells.
    let (probe, rss_create) = method.create_peak(agents)?;
    let rss_prune = method.prune_peak(agents, &probe)?;
    method.finish()?;
    #[allow(clippy::cast_precision_loss)] // bytes of disk: far below 2^53
    let disk = median(all.iter().map(|p| p.disk as f64).collect());
    #[allow(clippy::cast_possible_truncation)] // median of i64 values
    let disk = disk.round() as i64;
    let inodes: Vec<f64> = all
        .iter()
        .filter_map(|p| p.inodes)
        .map(|n| {
            #[allow(clippy::cast_precision_loss)]
            {
                n as f64
            }
        })
        .collect();
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let inodes = if inodes.is_empty() {
        None
    } else {
        Some(median(inodes).round() as i64)
    };
    let creates: Vec<f64> = all.iter().flat_map(|p| p.creates.iter().copied()).collect();
    let prunes: Vec<f64> = all.iter().flat_map(|p| p.prunes.iter().copied()).collect();
    Ok(Metrics {
        create_median_s: median(creates.clone()),
        create_p95_s: percentile(creates, 95.0),
        create_total_s: median(all.iter().map(|p| p.creates.iter().sum()).collect()),
        ready_first_s: median(all.iter().map(|p| p.readies[0]).collect()),
        // Later agents only: the first one (which may build a layer) is
        // reported on its own, so it does not skew this median.
        ready_median_s: if agents > 1 {
            median(
                all.iter()
                    .flat_map(|p| p.readies[1..].iter().copied())
                    .collect(),
            )
        } else {
            median(all.iter().map(|p| p.readies[0]).collect())
        },
        disk_added_bytes: disk,
        inodes_added: inodes,
        entries_added: median_u64(all.iter().map(|p| p.entries).collect()),
        rss_create_bytes: rss_create,
        rss_prune_bytes: rss_prune,
        prune_median_s: median(prunes.clone()),
        prune_p95_s: percentile(prunes, 95.0),
    })
}

fn tool_version(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(
            || "unknown".to_owned(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        )
}

fn load_average() -> String {
    let out = tool_version("uptime", &[]);
    out.split("load average").nth(1).map_or(out.clone(), |s| {
        s.trim_start_matches(['s', ':', ' ']).to_owned()
    })
}

/// The machine and tool versions, as rows of the summary's header table.
fn machine_rows(machine: &str, graft: &Path, work_fs: &str) -> String {
    let os = if cfg!(target_os = "macos") {
        format!("macOS {}", tool_version("sw_vers", &["-productVersion"]))
    } else {
        tool_version("uname", &["-sr"])
    };
    let cpu = if cfg!(target_os = "macos") {
        tool_version("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else {
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|c| {
                c.lines()
                    .find(|l| l.starts_with("model name"))
                    .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_owned())
            })
            .unwrap_or_else(|| "unknown".to_owned())
    };
    let cores = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    format!(
        "| machine | {} |\n| OS | {os} ({}) |\n| CPU | {cpu}, {cores} threads |\n\
         | filesystem | {work_fs} (dedicated volume) |\n| graft | {} |\n| git | {} |\n| node / npm | {} / {} |\n",
        if machine.is_empty() {
            "unspecified"
        } else {
            machine
        },
        std::env::consts::ARCH,
        tool_version(&graft.to_string_lossy(), &["--version"]),
        tool_version("git", &["--version"]),
        tool_version("node", &["--version"]),
        tool_version("npm", &["--version"]),
    )
}

fn header(args: &RunArgs, work_fs: &str) -> String {
    format!(
        "# Graft benchmark: grafts vs git worktrees vs full clones\n\n\
         | | |\n| --- | --- |\n{}\
         | runs | {} (after one discarded warm-up cell per fixture and method{}); cells with fewer than {MIN_SAMPLES} agents repeat until they have {MIN_SAMPLES} timed creations |\n\
         | load average at start | {} |\n| command | `{}` |\n\n\
         Each cell creates N workspaces one after another from the same fixture.\n\
         **create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone \
         need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a \
         passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces \
         present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` \
         does by default. Values are medians over runs, ± the spread ((max − min) / median).\n",
        machine_rows(&args.machine, &args.graft, work_fs),
        args.runs,
        if args.no_warmup {
            "; warm-up disabled"
        } else {
            ""
        },
        load_average(),
        std::env::args().collect::<Vec<_>>().join(" "),
    )
}

/// Runs one discarded single-agent cell per fixture and method. Page caches,
/// npm's cache and each fixture's git index start cold on first touch;
/// measuring that would only measure the machine's state.
fn warm_up(
    methods: &[String],
    fixtures: &[(&fixture::Spec, PathBuf, u64)],
    graft: &Path,
    work: &Path,
) -> anyhow::Result<()> {
    for (spec, dir, _) in fixtures {
        for method_name in methods {
            eprintln!(
                "graft-bench: warm-up {} {method_name} (discarded)",
                spec.name
            );
            let cell = work.join(format!("warmup-{}-{method_name}", spec.name));
            std::fs::create_dir_all(&cell)?;
            let mut method = make_method(method_name, graft, dir, &cell)?;
            one_pass(method.as_mut(), 1, work, spec)?;
            method.finish()?;
            let _ = std::fs::remove_dir_all(&cell);
        }
    }
    Ok(())
}

fn make_method(
    name: &str,
    graft: &Path,
    fixture: &Path,
    cell: &Path,
) -> anyhow::Result<Box<dyn Method>> {
    Ok(match name {
        "graft" => Box::new(GraftMethod::new(graft, fixture, cell, "reflink")?),
        "graft-fuse" => Box::new(GraftMethod::new(graft, fixture, cell, "fuse")?),
        "graft-nfs" => Box::new(GraftMethod::new(graft, fixture, cell, "nfs")?),
        "worktree" => Box::new(WorktreeMethod::new(fixture, cell)?),
        "clone-shared" => Box::new(SharedCloneMethod::new(fixture, cell)),
        _ => Box::new(CloneMethod::new(fixture, cell)),
    })
}

/// `--methods` with `graft` expanded per `--backends`.
fn expand_methods(methods: &[String], backends: &[String]) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for m in methods {
        if m != "graft" {
            out.push(m.clone());
            continue;
        }
        for b in backends {
            match b.as_str() {
                "reflink" => out.push("graft".to_owned()),
                "fuse" => out.push("graft-fuse".to_owned()),
                "nfs" => out.push("graft-nfs".to_owned()),
                other => anyhow::bail!("unknown backend {other:?}; expected reflink, fuse or nfs"),
            }
        }
    }
    Ok(out)
}

// One function per suite: splitting the loops would hide the run → fixture
// → method → agents order the CSV depends on.
#[allow(clippy::too_many_lines)]
fn run(args: &RunArgs) -> anyhow::Result<()> {
    let methods = expand_methods(&args.methods, &args.backends)?;
    let args = &RunArgs {
        methods,
        ..args.clone()
    };
    for m in &args.methods {
        anyhow::ensure!(
            [
                "graft",
                "graft-fuse",
                "graft-nfs",
                "worktree",
                "clone",
                "clone-shared"
            ]
            .contains(&m.as_str()),
            "unknown method {m:?}"
        );
    }
    anyhow::ensure!(args.runs >= 1, "--runs must be at least 1");
    let specs = args
        .fixtures
        .iter()
        .map(|f| fixture::spec(f))
        .collect::<anyhow::Result<Vec<_>>>()?;
    std::fs::create_dir_all(&args.work)?;
    std::fs::create_dir_all(&args.out)?;
    let work = args.work.canonicalize()?;
    let graft = args.graft.canonicalize().context("the --graft binary")?;
    let fs = graft_fs::filesystem_type(&work)?;
    let reflinks = graft_fs::probe_reflink(&work)?;

    let head = header(
        args,
        &format!(
            "{fs}, reflinks {}",
            if reflinks { "supported" } else { "unsupported" }
        ),
    );
    std::fs::write(args.out.join("header.md"), &head)?;
    let csv_path = args.out.join("results.csv");
    let mut csv = std::fs::File::create(&csv_path)?;
    writeln!(csv, "{CSV_HEADER}")?;

    let fixtures_dir = work.join("fixtures");
    let mut fixtures = Vec::new();
    for spec in &specs {
        let dir = fixture::ensure(&fixtures_dir, spec)?;
        let checkout = checkout_bytes(&dir)?;
        fixtures.push((spec, dir, checkout));
    }

    if !args.no_warmup {
        warm_up(&args.methods, &fixtures, &graft, &work)?;
    }

    let mut rows = Vec::new();
    for run_no in 1..=args.runs {
        for (spec, dir, checkout) in &fixtures {
            for method_name in &args.methods {
                for &agents in &args.agents {
                    let cell = work.join(format!("cell-{}-{method_name}-{agents}", spec.name));
                    if cell.exists() {
                        std::fs::remove_dir_all(&cell)?;
                    }
                    std::fs::create_dir_all(&cell)?;
                    let need = estimate(method_name, agents, spec, *checkout, reflinks);
                    let free = graft_fs::available_bytes(&work)?;
                    let margin = args.margin_gib << 30;
                    eprintln!(
                        "graft-bench: run {run_no}/{} {} {method_name} x{agents}",
                        args.runs, spec.name
                    );
                    let outcome = if need.saturating_add(margin) > free {
                        Err(format!(
                            "skipped: needs ~{}, {} free with a {} GiB margin",
                            graft_fs::human_bytes(need),
                            graft_fs::human_bytes(free),
                            args.margin_gib
                        ))
                    } else {
                        let mut method = make_method(method_name, &graft, dir, &cell)?;
                        measure(method.as_mut(), agents, &work, spec)
                            .map_err(|e| format!("error: {e:#}"))
                    };
                    if let Err(why) = &outcome {
                        eprintln!("graft-bench:   {why}");
                    }
                    let row = Row {
                        run: run_no,
                        fixture: spec.name.to_owned(),
                        files: fixture::tracked_files(spec),
                        method: method_name.clone(),
                        agents,
                        outcome,
                    };
                    writeln!(csv, "{}", row.to_csv())?;
                    csv.flush()?;
                    rows.push(row);
                    let _ = std::fs::remove_dir_all(&cell);
                }
            }
        }
    }
    std::fs::write(args.out.join("summary.md"), report::summary(&rows, &head))?;
    eprintln!("graft-bench: wrote {} and summary.md", csv_path.display());
    Ok(())
}

fn summarize(dir: &Path) -> anyhow::Result<()> {
    let results = dir.join("results.csv");
    let workloads_csv = dir.join("workloads.csv");
    anyhow::ensure!(
        results.exists() || workloads_csv.exists(),
        "no results.csv or workloads.csv in {}",
        dir.display()
    );
    if results.exists() {
        let rows = report::read_csv(&results)?;
        let head = std::fs::read_to_string(dir.join("header.md")).unwrap_or_default();
        std::fs::write(dir.join("summary.md"), report::summary(&rows, &head))?;
    }
    if workloads_csv.exists() {
        let rows = workloads::read_csv(&workloads_csv)?;
        let head = std::fs::read_to_string(dir.join("workloads-header.md")).unwrap_or_default();
        std::fs::write(dir.join("workloads.md"), workloads::summary(&rows, &head))?;
    }
    Ok(())
}

fn workloads_header(args: &WorkloadArgs, work_fs: &str) -> String {
    format!(
        "# Graft benchmark: workloads inside grafts vs git worktrees\n\n\
         | | |\n| --- | --- |\n{}\
         | runs | {} (a fresh workspace per method each run); {} timed samples per workload after one discarded warm-up |\n\
         | load average at start | {} |\n| command | `{}` |\n\n\
         Each run creates one ready workspace per method (setup not timed: grafts build or reuse the \
         `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians \
         over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: \
         ADR 0010.\n",
        machine_rows(&args.machine, &args.graft, work_fs),
        args.runs,
        args.samples,
        load_average(),
        std::env::args().collect::<Vec<_>>().join(" "),
    )
}

#[allow(clippy::too_many_lines)]
fn run_workloads(args: &WorkloadArgs) -> anyhow::Result<()> {
    let methods = expand_methods(&args.methods, &args.backends)?;
    for m in &methods {
        anyhow::ensure!(
            [
                "graft",
                "graft-fuse",
                "graft-nfs",
                "worktree",
                "clone",
                "clone-shared"
            ]
            .contains(&m.as_str()),
            "unknown method {m:?}"
        );
    }
    anyhow::ensure!(
        args.runs >= 1 && args.samples >= 1,
        "--runs and --samples must be at least 1"
    );
    // Unset means "whatever this fixture's kind supports": a plain tree has
    // no build and no test, a Node fixture no `cargo` workloads.
    let selected = if args.workloads.is_empty() {
        None
    } else {
        Some(
            args.workloads
                .iter()
                .map(|w| workloads::Workload::parse(w))
                .collect::<anyhow::Result<Vec<_>>>()?,
        )
    };
    let specs = args
        .fixtures
        .iter()
        .map(|f| fixture::spec(f))
        .collect::<anyhow::Result<Vec<_>>>()?;
    std::fs::create_dir_all(&args.work)?;
    std::fs::create_dir_all(&args.out)?;
    let work = args.work.canonicalize()?;
    let graft = args.graft.canonicalize().context("the --graft binary")?;
    let fs = graft_fs::filesystem_type(&work)?;
    let reflinks = graft_fs::probe_reflink(&work)?;
    let head = workloads_header(
        args,
        &format!(
            "{fs}, reflinks {}",
            if reflinks { "supported" } else { "unsupported" }
        ),
    );
    std::fs::write(args.out.join("workloads-header.md"), &head)?;
    let csv_path = args.out.join("workloads.csv");
    let mut csv = std::fs::File::create(&csv_path)?;
    writeln!(csv, "{}", workloads::CSV_HEADER)?;

    let mut rows = Vec::new();
    for run_no in 1..=args.runs {
        for spec in &specs {
            let dir = fixture::ensure(&work.join("fixtures"), spec)?;
            for method_name in &methods {
                eprintln!(
                    "graft-bench: workloads run {run_no}/{} {} {method_name}",
                    args.runs, spec.name
                );
                let cell = work.join(format!("workloads-{}-{method_name}", spec.name));
                if cell.exists() {
                    std::fs::remove_dir_all(&cell)?;
                }
                std::fs::create_dir_all(&cell)?;
                let chosen: Vec<workloads::Workload> = selected
                    .clone()
                    .unwrap_or_else(|| workloads::Workload::for_kind(spec.kind).to_vec());
                let mut record = |w: &str, outcome: Result<workloads::Samples, String>| {
                    if let Err(why) = &outcome {
                        eprintln!("graft-bench:   {w}: {why}");
                    }
                    let row = workloads::WorkloadRow {
                        run: run_no,
                        fixture: spec.name.to_owned(),
                        method: method_name.clone(),
                        workload: w.to_owned(),
                        outcome,
                    };
                    writeln!(csv, "{}", row.to_csv())?;
                    csv.flush()?;
                    rows.push(row);
                    anyhow::Ok(())
                };
                let setup = make_method(method_name, &graft, &dir, &cell).and_then(|mut m| {
                    let ws = workloads::prepare(m.as_mut(), spec)?;
                    Ok((m, ws))
                });
                match setup {
                    Ok((mut method, ws)) => {
                        let mut chosen = chosen.clone();
                        if method_name.starts_with("graft") {
                            chosen.extend(workloads::Workload::NATIVE);
                        }
                        workloads::run_all(
                            &ws,
                            spec,
                            method.as_ref(),
                            &chosen,
                            args.samples,
                            |w, outcome| record(w.name(), outcome),
                        )?;
                        method.prune(0, &ws)?;
                        method.finish()?;
                    }
                    Err(e) => {
                        for w in &chosen {
                            record(w.name(), Err(format!("setup failed: {e:#}")))?;
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&cell);
            }
        }
    }
    std::fs::write(
        args.out.join("workloads.md"),
        workloads::summary(&rows, &head),
    )?;
    eprintln!("graft-bench: wrote {} and workloads.md", csv_path.display());
    Ok(())
}

fn landing_header(args: &LandArgs, work_fs: &str) -> String {
    format!(
        "# Graft benchmark: the landing path\n\n\
         | | |\n| --- | --- |\n{}\
         | runs | {} per method, on a fresh Root clone and a fresh bare `origin` each time |\n\
         | load average at start | {} |\n| command | `{}` |\n\n\
         The same change (one edited file and one new file) is made in each method's workspace.\n\
         **land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and\n\
         `git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`\n\
         followed by the same test gate, so both sides run the same work. Every method's pushed branch\n\
         and merged `main` are compared by tree hash: the same change must produce the same content.\n",
        machine_rows(&args.machine, &args.graft, work_fs),
        args.runs,
        load_average(),
        std::env::args().collect::<Vec<_>>().join(" "),
    )
}

fn run_landing(args: &LandArgs) -> anyhow::Result<()> {
    for m in &args.methods {
        anyhow::ensure!(
            ["graft", "graft-fuse", "worktree", "clone-shared"].contains(&m.as_str()),
            "unknown landing method {m:?}"
        );
    }
    anyhow::ensure!(args.runs >= 1, "--runs must be at least 1");
    let specs = args
        .fixtures
        .iter()
        .map(|f| fixture::spec(f))
        .collect::<anyhow::Result<Vec<_>>>()?;
    std::fs::create_dir_all(&args.work)?;
    std::fs::create_dir_all(&args.out)?;
    let work = args.work.canonicalize()?;
    let graft = args.graft.canonicalize().context("the --graft binary")?;
    let fs = graft_fs::filesystem_type(&work)?;
    let reflinks = graft_fs::probe_reflink(&work)?;
    let head = landing_header(
        args,
        &format!(
            "{fs}, reflinks {}",
            if reflinks { "supported" } else { "unsupported" }
        ),
    );
    std::fs::write(args.out.join("landing-header.md"), &head)?;
    let csv_path = args.out.join("landing.csv");
    let mut csv = std::fs::File::create(&csv_path)?;
    writeln!(csv, "{}", landing::CSV_HEADER)?;
    let mut rows = Vec::new();
    for spec in &specs {
        let dir = fixture::ensure(&work.join("fixtures"), spec)?;
        for run_no in 1..=args.runs {
            // Alternate which method runs first: the second run in a round
            // inherits the first one's footprint, and on a loop-mounted
            // volume that is 70-120 ms of a landing.
            let mut order: Vec<&String> = args.methods.iter().collect();
            if run_no % 2 == 0 {
                order.reverse();
            }
            for method in order {
                eprintln!(
                    "graft-bench: landing {} {method} run {run_no}/{}",
                    spec.name, args.runs
                );
                landing::run_round(method, run_no, &graft, &dir, &work, spec, |row| {
                    writeln!(csv, "{}", row.to_csv())?;
                    csv.flush()?;
                    rows.push(row);
                    anyhow::Ok(())
                })?;
            }
        }
    }
    std::fs::write(args.out.join("landing.md"), landing::summary(&rows, &head))?;
    eprintln!("graft-bench: wrote {} and landing.md", csv_path.display());
    Ok(())
}

/// The header's `machine` row: which machine and which commit a directory
/// was measured on.
fn run_machine(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(dir.join("header.md")).ok()?;
    head.lines().find_map(|line| {
        line.strip_prefix("| machine |")
            .map(|rest| rest.trim().trim_end_matches('|').trim().to_owned())
    })
}

/// Writes `gate.md` and returns whether the gate passed.
fn run_gate(dir: &Path, default: &str) -> anyhow::Result<bool> {
    let mut checks = Vec::new();
    let results = dir.join("results.csv");
    if results.exists() {
        checks.extend(gate::matrix_checks(&report::read_csv(&results)?));
    }
    let workloads_csv = dir.join("workloads.csv");
    if workloads_csv.exists() {
        checks.extend(gate::workload_checks(&workloads::read_csv(&workloads_csv)?));
    }
    anyhow::ensure!(
        !checks.is_empty(),
        "nothing to compare in {}: need graft and worktree rows in results.csv or workloads.csv",
        dir.display()
    );
    checks.sort_by(|a, b| {
        report::fixture_order(&a.fixture)
            .cmp(&report::fixture_order(&b.fixture))
            .then_with(|| a.fixture.cmp(&b.fixture))
    });
    let md = gate::render(&checks, default, run_machine(dir).as_deref());
    std::fs::write(dir.join("gate.md"), &md)?;
    let passed = gate::passes(&checks, default);
    eprintln!(
        "graft-bench: gate {} ({}); see {}",
        if passed { "passed" } else { "failed" },
        default,
        dir.join("gate.md").display()
    );
    Ok(passed)
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Cmd::Run(args) => run(&args),
        Cmd::Summarize { dir } => summarize(&dir),
        Cmd::Workloads(args) => run_workloads(&args),
        Cmd::Landing(args) => run_landing(&args),
        Cmd::Export { dir, date } => {
            let (json, md) = export::export(&dir, &date)?;
            eprintln!("graft-bench: wrote {} and {}", json.display(), md.display());
            Ok(())
        }
        Cmd::Gate { dir, default } => {
            if run_gate(&dir, &default)? {
                Ok(())
            } else {
                std::process::exit(1)
            }
        }
        Cmd::Fixture { name, dir } => {
            let path = fixture::ensure(&dir, &fixture::spec(&name)?)?;
            #[allow(clippy::print_stdout)] // The path is this command's output.
            {
                println!("{}", path.display());
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_scale_with_agents_and_respect_reflinks() {
        let spec = fixture::spec("large").unwrap();
        let checkout = 800 << 20;
        let wt1 = estimate("worktree", 1, &spec, checkout, true);
        let wt16 = estimate("worktree", 16, &spec, checkout, true);
        assert!(wt16 > 15 * (wt1 - (spec.deps * spec.dep_files) as u64 * 8192));
        let graft = estimate("graft", 16, &spec, checkout, true);
        assert!(
            graft < wt16 / 10,
            "reflinked grafts must be estimated far smaller"
        );
        assert_eq!(
            estimate("graft", 16, &spec, checkout, false),
            estimate("clone", 16, &spec, checkout, false)
        );
    }

    /// A method that creates a minimal Node project per workspace, so the
    /// whole measure loop runs without the graft binary.
    struct Fake {
        dir: PathBuf,
        created: usize,
        pruned: usize,
        resets: usize,
    }

    impl Method for Fake {
        fn create(&mut self, i: usize) -> anyhow::Result<PathBuf> {
            let path = self.dir.join(format!("w{i}"));
            std::fs::create_dir(&path)?;
            std::fs::write(
                path.join("package.json"),
                r#"{"name":"w","scripts":{"test":"node -e 0"}}"#,
            )?;
            // Something measurable on disk.
            std::fs::write(path.join("blob"), vec![7u8; 4 << 20])?;
            self.created += 1;
            Ok(path)
        }
        fn needs_install(&self) -> bool {
            false
        }
        fn prune(&mut self, _i: usize, path: &Path) -> anyhow::Result<()> {
            std::fs::remove_dir_all(path)?;
            self.pruned += 1;
            Ok(())
        }
        fn reset(&mut self) -> anyhow::Result<()> {
            self.resets += 1;
            Ok(())
        }
        fn finish(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn measure_repeats_small_cells_and_cleans_up() {
        if Command::new("npm").arg("--version").output().is_err() {
            assert!(
                std::env::var_os("GRAFT_E2E_REQUIRE_NPM").is_none(),
                "npm is required but missing"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut fake = Fake {
            dir: dir.path().to_owned(),
            created: 0,
            pruned: 0,
            resets: 0,
        };
        let spec = fixture::spec("tiny").unwrap_or(fixture::TINY);
        let m = measure(&mut fake, 2, dir.path(), &spec).unwrap();
        // 2 agents need 3 passes to reach MIN_SAMPLES creations, plus the
        // one creation and removal of the peak-RSS probe.
        assert_eq!((fake.created, fake.pruned, fake.resets), (7, 7, 3));
        assert!(m.create_median_s > 0.0 && m.ready_median_s >= m.create_median_s);
        assert!(m.create_total_s >= m.create_median_s);
        // Disk deltas are not asserted: on a shared temporary directory
        // other processes move free space. Real runs use a dedicated volume.
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "workspaces left behind"
        );
    }

    #[test]
    fn median_of_even_and_odd() {
        assert!((median(vec![3.0, 1.0, 2.0]) - 2.0).abs() < 1e-9);
        assert!((median(vec![4.0, 1.0, 2.0, 3.0]) - 2.5).abs() < 1e-9);
    }
}
