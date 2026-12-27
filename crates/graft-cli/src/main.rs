//! `graft`, the command-line interface.
//!
//! Graft gives every agent a copy-on-write view of one shared Root plus a
//! private delta. This binary is how people and scripts drive it.

#![forbid(unsafe_code)]

mod adopt;
mod agent;
mod base;
mod blueprints;
mod capability;
mod compare;
mod copy_warning;
mod daemon;
mod deps;
mod diagnostics;
mod doctor;
mod exec;
mod forecast;
mod fsck;
mod grafts;
mod integrate;
mod land;
mod landing;
mod layers;
mod materialize;
mod outside_deps;
mod plan;
mod ports;
mod processes;
mod radar;
mod reflink_rings;
mod refs;
mod rings;
mod root;
mod run;
mod schema_note;
mod shell;
mod sidecars;
mod space;
mod stats;
mod telemetry;
mod timing;
mod virtual_grafts;

use std::io::Write;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use graft_core::{Config, GraftError, GraftHome};
use tracing_subscriber::EnvFilter;

/// Environment variable holding a `tracing` filter; overrides `config.toml`.
const LOG_ENV: &str = "GRAFT_LOG";
const DEFAULT_LOG_FILTER: &str = "warn";

/// Copy-on-write workspaces for parallel agents.
#[derive(Debug, Parser)]
#[command(name = "graft", version, about, propagate_version = true)]
#[command(arg_required_else_help = true)]
struct Cli {
    /// The Root to act on: a path inside its repository (or one of its
    /// grafts). Defaults to the current directory; from a directory in no
    /// repository, such as `/workspace` holding `/workspace/repo`, the one
    /// Root registered below it. A command that names a graft finds it in
    /// this directory's Root first, then in the one registered Root that has
    /// a graft of that name, so `graft path <name>` works anywhere; pass
    /// this when two Roots use the name.
    #[arg(long, global = true, value_name = "PATH")]
    root: Option<std::path::PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Register the current git repository as a Root.
    Init(root::InitArgs),
    /// Show the Root for the current git repository.
    Root(root::RootArgs),
    /// Remove a Root's records under `$GRAFT_HOME` without touching any file:
    /// e.g. a second Root left for one repository. Refuses while the Root
    /// holds grafts; `graft prune` them first.
    Forget(root::ForgetArgs),
    /// Create a graft: a workspace of its own, checked out from Root.
    New(grafts::NewArgs),
    /// Register an existing directory (a worktree, a checkout made by hand,
    /// an agent's copy) as a graft, so status, diff, radar and integrate
    /// work on it where it is.
    Adopt(adopt::AdoptArgs),
    /// List grafts with their state, branch, last use, changes and disk use,
    /// or, outside every Root, the Roots registered on this machine.
    Ls(grafts::LsArgs),
    /// Print a graft's working-tree path, e.g. `cd "$(graft path auth)"`.
    Path(grafts::PathArgs),
    /// Run a command in a graft's directory without confinement.
    Exec(exec::ExecArgs),
    /// Print a graft's blueprint environment (secrets redacted).
    Env(blueprints::EnvArgs),
    /// Show what changed in a graft since its base.
    Status(grafts::StatusArgs),
    /// Show a graft's changes as a unified diff (`--stat` for a summary);
    /// with no name, the graft containing the current directory, else a
    /// summary of every live graft.
    Diff(grafts::DiffArgs),
    /// Show a graft's op log: every write, rename and delete, in order.
    Log(grafts::LogArgs),
    /// Serve a revision read-only as a graft of its own, keyed by its commit;
    /// prints its path. The baseline for "is this failure mine?".
    #[command(
        long_about = "Serve a revision read-only as a graft of its own, keyed by its commit

`graft ref origin/main` makes a graft that holds exactly that revision and
prints its path, one line, so `B=\"$(graft ref origin/main)\"` composes. The
graft is keyed by the commit the ref resolves to: a second call finds it and
prints the same path at once, and a ref that has moved makes a new graft,
leaving the old one as it was. Prune a stale one with `graft prune`.

It is read-only in the kernel, not by convention: every write, rename,
create and delete is refused (EROFS, or EACCES through macOS's NFS client),
and `claim`, `run`, `bud`, `ring`,
`materialize`, `import`, `rebase`, `integrate` and `land` refuse it by name.
It holds no delta, so it is not a live graft: Radar does not see it and
`graft ls` lists ref grafts separately. `--clone-ignored` serves git-ignored
directories of Root's working tree (a `node_modules`) read-only instead of
copying them, and the layers of graft.toml at that commit are shared from
the layer cache rather than built again.

`graft compare` runs a command in a graft and in a ref graft and says whose
failure it is; `graft diff --against <ref>` reviews a delta against it.",
        after_help = "Examples:\n  B=\"$(graft ref origin/main)\"\n  graft ref origin/main --clone-ignored web/node_modules\n  graft ref v0.3.0 --json\n  graft prune ref-1a2b3c4d5e6f"
    )]
    Ref(refs::RefArgs),
    /// Run a command in a graft and in a ref graft, and say whose failure it
    /// is: pre-existing, yours, or fixed.
    #[command(
        long_about = "Run a command in a graft and in a ref graft, and say whose failure it is

Both sides run under the same confinement (the gate's, ADR 0053): a write
policy of the tree plus a home and temp directory of their own, the same
shell and environment. The command, the exit statuses and a normalised
failure signature are captured for each side, and the verdict is plain:

- `pre-existing`: both fail, with the same failing tests;
- `yours`: the ref side passes and yours does not;
- `fixed`: the ref side fails and yours passes;
- `both pass`;
- `different`: both fail, on different tests (the names only yours fails
  are listed).

Timings, temporary paths and the two tree paths are normalised away before
signatures are compared, and nothing else is: the command's own output is
shown for each side exactly as it ran. The ref side runs in a disposable
writable copy of the ref graft, so a command that writes inside its tree
behaves the same on both sides; the copy is discarded when the comparison
ends. Exit status 0 means your tree adds no failure.",
        after_help = "Examples:\n  graft compare auth -- cargo test -q\n  graft compare auth --against origin/main -- pnpm playwright test\n  graft compare auth -- pytest -q --json"
    )]
    Compare(compare::CompareArgs),
    /// Remove grafts. Refuses if work would be lost (not on Root or a
    /// branch, including edits made in a landed graft's stale tree), unless
    /// --discard (or --force). `--dry-run` says what each prune would do,
    /// and the space it would free, without changing anything.
    Prune(grafts::PruneArgs),
    /// Write a graft's files out as a plain directory or a branch (commit, push) for a PR.
    Materialize(materialize::MaterializeArgs),
    /// Make a graft's files match a directory or branch (after materialize).
    Import(materialize::ImportArgs),
    /// Fork a graft in constant time: same base, a copy of its delta.
    Bud(rings::BudArgs),
    /// Checkpoint a graft's delta as a ring (named, or `ring-<n>`);
    /// `--list` lists its rings instead.
    Ring(rings::RingArgs),
    /// Return a graft to one of its rings (reversible: it rings first).
    Rewind(rings::RewindArgs),
    /// Split a task into an ordered DAG of grafts along the code's
    /// dependency graph; --apply creates the ready ones.
    Plan(plan::PlanArgs),
    /// Claim files or symbols for a graft, if no other live graft holds them.
    Claim(plan::ClaimArgs),
    /// List live claims and recently refused writes.
    Claims(plan::ClaimsArgs),
    /// Show the TCP ports graft processes listen on and which graft each
    /// belongs to; --free names a port no process is listening on.
    #[command(
        long_about = "Show the TCP ports graft processes listen on and which graft each belongs to

A dev server is a process with a working directory and a socket, and the
working directory says which graft it serves. Three agents starting vite in
three grafts get 5173, 5174 and 5175, and nothing in `graft ls`, `graft
radar` or git says who owns what. This reads the process table and names the
graft behind every listening port, so \"is this port mine?\" is answered from
graft's own output.

Linux reads /proc/net/tcp and each process's open sockets; macOS asks
`lsof -n -P -iTCP -sTCP:LISTEN`. Both see only the processes they may read:
another user's process is invisible, and the Linux reading reports how many
listening sockets it could not attribute while lsof cannot tell. When
neither can be read, graft says nothing was checked rather than reporting
that no port is held.

--free prints one port that nothing is listening on and no live graft has
reserved, for PORT=\"$(graft ports --free)\". That is a reading of this
moment, not a reservation: it proves no known graft process holds the port,
not that nothing on the machine will take it first. Two agents asking at the
same moment get the same port, so give each its own --from.",
        after_help = "Examples:\n  graft ports\n  graft ports --json\n  PORT=\"$(graft ports --free)\"\n  PORT=\"$(graft ports --free --from 5200)\""
    )]
    Ports(ports::PortsArgs),
    /// Show overlapping work across live grafts: same file, same symbol,
    /// merge conflicts, or tests that fail only when merged; --forecast
    /// merges a set in memory to name what integrating it would conflict on.
    Radar(radar::RadarArgs),
    /// Run a command confined to a graft: it can only write inside it.
    Run(run::RunArgs),
    /// Internal: delete working trees `graft prune` moved aside.
    #[command(name = "__empty-trash", hide = true)]
    EmptyTrash,
    /// Internal: confine this process, then run the command (Linux).
    #[command(name = "__confine", hide = true)]
    Confine(run::ConfineArgs),
    /// Land grafts in Root through the queue: merge, test, commit.
    #[command(
        long_about = "Land grafts in Root through the queue: merge, test, commit

Each graft is merged onto the target's head in a scratch checkout and lands
only if its test gate passes. Set the gate once in graft.toml:

  [integrate]
  test = \"cargo test -q\"

Commit the file and approve the command with `graft trust` before it runs.
The gate runs under bash when it is on PATH (else sh) with a writable home
and TMPDIR of its own outside the checkout; `shell` pins another.
`--test CMD` uses a gate for one call instead, needing no trust. With no gate
set, grafts land untested and graft says so. Everything else the table takes
(`resolver`, `timeout_secs`, `shell`, `mode`, `branch`) is in
docs/blueprint.md.

To land on the branch Root has checked out and push it in one command, use
`graft land`. `--commit` and `--push` here are the same thing, because that
is the sequence crews run by hand.",
        after_help = "Examples:\n  graft integrate auth api\n  graft integrate auth --test \"cargo test -q\" --dry-run"
    )]
    Integrate(integrate::IntegrateArgs),
    /// Land grafts: integrate, commit and push, in one command.
    #[command(
        long_about = "Land grafts: integrate, commit and push, in one command

Each graft is integrated onto the branch Root has checked out with the same
machinery as `graft integrate` (merge, test gate, commit), so its changes
are a commit on that branch. Then the branch is pushed to the upstream it is
configured to follow. Each step is reported, and none is invented:

- a commit is made only when the landing's own files are left staged or
  modified in Root, and it holds exactly those files, never another
  thread's staged work;
- `--no-push` stops after the commit step;
- with no upstream branch nothing is landed, and the message says how to set
  one;
- a refused push leaves the local commit in place and says how to reconcile.

A graft that has already landed is reported as landed and still pushed, so
`graft land` can be re-run after a rejected push. `graft integrate --commit`
and `--push` are aliases for `graft land --no-push` and `graft land`.",
        after_help = "Examples:\n  graft land auth\n  graft land auth api --no-push\n  graft land auth -m \"feat: land auth\" --dry-run"
    )]
    Land(land::LandArgs),
    /// Show the integrate queue: what landed, what is waiting, what stopped.
    #[command(
        long_about = "Show the integrate queue: what landed, what is waiting, what stopped

A request that can never run again — its graft was pruned, or is no longer
live, so `graft integrate` would refuse it — stays in the queue until it is
removed. `--prune` lists those requests, then removes them; landed requests
stay unless `--all` is given. `--dry-run` lists them and removes nothing.",
        after_help = "Examples:\n  graft queue --verbose\n  graft queue --prune --dry-run\n  graft queue --prune --all"
    )]
    Queue(integrate::QueueArgs),
    /// Move a graft onto Root's current head, merging its changes.
    Rebase(integrate::RebaseArgs),
    /// Continue a landed graft: make it live again on the branch it landed
    /// on, so a fix round lands as a new commit instead of a new graft.
    Reopen(integrate::ReopenArgs),
    /// Approve the layer commands and sandbox paths declared in graft.toml.
    Trust(layers::TrustArgs),
    /// Remove layers no graft uses.
    Gc(layers::GcArgs),
    /// Show or stop graftd, the daemon that serves virtual grafts.
    Daemon(daemon::Args),
    /// Serve Graft's tools to an agent over MCP (stdio), for this Root.
    Mcp,
    /// Report platform, filesystem, reflink and FUSE/NFS support, and what
    /// each Root and its grafts occupy.
    Doctor(doctor::Args),
    /// Show what graftd has served: operations, latency, cache, memory.
    Stats(stats::Args),
    /// Opt in to, inspect or opt out of anonymous usage telemetry.
    Telemetry(telemetry::Args),
    /// Internal: send queued telemetry in the background.
    #[command(name = "__telemetry-send", hide = true)]
    TelemetrySend,
    /// Check this Root's stored state: database, op log replay, blobs,
    /// layers and working trees. Read-only.
    Fsck(fsck::Args),
}

/// What a command prints: `stdout` as is, each warning on stderr.
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub stdout: String,
    pub warnings: Vec<String>,
    /// Context printed on stderr, e.g. what `graft diff` compared against.
    pub notes: Vec<String>,
    /// Printed instead of `stdout` when set (a command's `--json`).
    pub json: Option<serde_json::Value>,
}

impl Output {
    pub(crate) fn stdout(stdout: String) -> Self {
        Self {
            stdout,
            ..Self::default()
        }
    }

    /// Uses `value` as the output when `json` is set.
    pub(crate) fn json_if(mut self, json: bool, value: impl FnOnce() -> serde_json::Value) -> Self {
        if json {
            self.json = Some(value());
        }
        self
    }
}

/// What every command gets: `$GRAFT_HOME` and the config, or why they could
/// not be loaded. Kept as results so `doctor` can report the failures.
pub(crate) struct Environment {
    pub home: Result<GraftHome, GraftError>,
    pub config: Option<Result<Config, GraftError>>,
    /// The global `--root`, if given.
    pub root: Option<std::path::PathBuf>,
}

impl Environment {
    fn load(root: Option<std::path::PathBuf>) -> Self {
        let home = GraftHome::resolve();
        let config = home.as_ref().ok().map(Config::load);
        Self { home, config, root }
    }

    /// Where to look for the Root: `--root`, else the current directory.
    pub(crate) fn start(&self) -> &std::path::Path {
        self.root
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("."))
    }

    /// `$GRAFT_HOME`, for commands that cannot run without a usable home and
    /// a valid config. `doctor` reports these problems instead.
    pub(crate) fn require_home(&self) -> anyhow::Result<&GraftHome> {
        let home = self.home.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
        if let Some(Err(e)) = &self.config {
            anyhow::bail!("{e}");
        }
        Ok(home)
    }
}

fn init_logging(config: Option<&Config>) {
    let configured = config.and_then(|c| c.log.filter.as_deref());
    let (filter, source) = match (std::env::var(LOG_ENV), configured) {
        (Ok(f), _) if !f.is_empty() => (f, LOG_ENV),
        (_, Some(f)) => (f.to_owned(), "config.toml"),
        (_, None) => (DEFAULT_LOG_FILTER.to_owned(), "default"),
    };
    let (env_filter, invalid) = match EnvFilter::try_new(&filter) {
        Ok(f) => (f, None),
        Err(e) => (EnvFilter::new(DEFAULT_LOG_FILTER), Some(e)),
    };
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        // Colour only a terminal: logs redirected to a file stay greppable.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_target(false)
        .init();
    if let Some(e) = invalid {
        tracing::warn!(filter, source, error = %e, "invalid log filter, using \"warn\"");
    }
}

/// This invocation's request ID: `$GRAFT_REQUEST_ID` when a caller set a
/// valid one, else a new random one (ADR 0031). Graft processes this one
/// starts get it through [`graft_daemon::client::request_id`].
fn request_id() -> graft_core::RequestId {
    let given = std::env::var(graft_core::REQUEST_ID_ENV)
        .ok()
        .filter(|s| !s.is_empty());
    if let Some(given) = given {
        match given.parse() {
            Ok(id) => return id,
            Err(e) => tracing::warn!(error = %e, "ignoring {}", graft_core::REQUEST_ID_ENV),
        }
    }
    graft_core::RequestId::random().unwrap_or_else(|_| graft_core::RequestId::unknown())
}

fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    let env = Environment::load(cli.root.clone());
    init_logging(env.config.as_ref().and_then(|c| c.as_ref().ok()));
    if let Ok(home) = &env.home {
        graft_core::crash::install_panic_hook(home, "graft", env!("CARGO_PKG_VERSION"));
    }
    let request = request_id();
    graft_daemon::client::set_request_id(&request);
    let _span = tracing::info_span!("graft", request = %request).entered();

    let name = telemetry_name();
    let started = std::time::Instant::now();
    let result = execute(cli.command, &env);
    if let Some(name) = name {
        telemetry::after_command(&env, name, &result, started.elapsed());
    }
    result
}

/// The subcommand to record in telemetry, if any: a public command other
/// than `telemetry` itself, `exec` (which replaces this process), and the
/// long-running `mcp` server (whose tool calls are recorded one by one).
/// A leading global `--root PATH` is skipped.
fn telemetry_name() -> Option<&'static str> {
    let mut args = std::env::args().skip(1);
    let mut given = args.next()?;
    if given == "--root" {
        args.next()?;
        given = args.next()?;
    } else if given.starts_with("--root=") {
        given = args.next()?;
    }
    KNOWN_COMMANDS.iter().copied().find(|k| *k == given)
}

/// Every public subcommand, as telemetry names it.
const KNOWN_COMMANDS: &[&str] = &[
    "init",
    "root",
    "forget",
    "new",
    "adopt",
    "ls",
    "path",
    "env",
    "status",
    "diff",
    "log",
    "ref",
    "compare",
    "prune",
    "materialize",
    "import",
    "bud",
    "ring",
    "rewind",
    "plan",
    "claim",
    "claims",
    "ports",
    "radar",
    "run",
    "integrate",
    "land",
    "queue",
    "rebase",
    "reopen",
    "trust",
    "gc",
    "daemon",
    "doctor",
    "stats",
    "fsck",
];

/// Runs one parsed command and prints its output.
#[allow(clippy::too_many_lines)] // one arm per command, read top to bottom
/// Prints a command's warnings on stderr and its output (or JSON) on
/// stdout.
fn emit(output: Output) -> anyhow::Result<()> {
    {
        let mut stderr = std::io::stderr().lock();
        for warning in &output.warnings {
            let _ = writeln!(stderr, "graft: warning: {warning}");
        }
        for note in &output.notes {
            let _ = writeln!(stderr, "graft: {note}");
        }
    }
    let text = match &output.json {
        Some(v) => v.to_string() + "\n",
        None => output.stdout,
    };
    write_stdout(text.as_bytes())
}

/// Status for a command whose stdout reader went away, as a shell reports
/// a process killed by `SIGPIPE` (128 + 13).
const STDOUT_CLOSED_EXIT: u8 = 141;

/// Stdout's reader closed early, as in `graft diff x | head`.
#[derive(Debug)]
struct StdoutClosed;

impl std::fmt::Display for StdoutClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stdout closed")
    }
}

impl std::error::Error for StdoutClosed {}

/// Writes and flushes `bytes` on stdout. A closed reader becomes
/// [`StdoutClosed`], which `main` turns into a quiet exit.
pub(crate) fn write_stdout(bytes: &[u8]) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Err(StdoutClosed.into()),
        r => r.context("writing to stdout"),
    }
}

fn execute(command: Command, env: &Environment) -> anyhow::Result<ExitCode> {
    let ok = |r: anyhow::Result<Output>| r.map(|o| (o, ExitCode::SUCCESS));
    let (output, code) = match command {
        Command::Init(args) => ok(root::init(&args, env))?,
        Command::Root(args) => ok(root::show(&args, env))?,
        Command::Forget(args) => ok(root::forget(&args, env))?,
        Command::New(args) => {
            let created = grafts::new(&args, env)?;
            match args.command() {
                [] => (created, ExitCode::SUCCESS),
                command => {
                    // The summary first: the command may take over the
                    // terminal (an agent, a shell).
                    emit(created)?;
                    run::run(&run::RunArgs::start(args.name(), command.to_vec()), env)?
                }
            }
        }
        Command::Adopt(args) => ok(adopt::adopt(&args, env))?,
        Command::Ls(args) => ok(grafts::ls(&args, env))?,
        Command::Path(args) => ok(grafts::path(&args, env))?,
        Command::Exec(args) => return exec::exec(&args, env),
        Command::Status(args) => ok(grafts::status(&args, env))?,
        Command::Env(args) => ok(blueprints::env(&args, env))?,
        Command::Diff(args) => ok(grafts::diff(&args, env))?,
        Command::Log(args) => ok(grafts::log(&args, env))?,
        Command::Ref(args) => ok(refs::run(&args, env))?,
        Command::Compare(args) => compare::run(&args, env)?,
        Command::Prune(args) => grafts::prune(&args, env)?,
        Command::Materialize(args) => ok(materialize::materialize(&args, env))?,
        Command::Import(args) => ok(materialize::import(&args, env))?,
        Command::Bud(args) => ok(rings::bud(&args, env))?,
        Command::Ring(args) => ok(rings::ring(&args, env))?,
        Command::Rewind(args) => ok(rings::rewind(&args, env))?,
        Command::Plan(args) => ok(plan::run_plan(&args, env))?,
        Command::Claim(args) => plan::claim(&args, env)?,
        Command::Claims(args) => ok(plan::claims(&args, env))?,
        Command::Ports(args) => ok(ports::ports(&args, env))?,
        Command::Radar(args) => ok(radar::radar(&args, env))?,
        Command::Run(args) => run::run(&args, env)?,
        Command::Confine(args) => (Output::default(), run::confine(&args)?),
        Command::Integrate(args) if args.lands() => {
            land::land(&land::LandArgs::from_integrate(&args), env)?
        }
        Command::Integrate(args) => integrate::integrate(&args, env)?,
        Command::Land(args) => land::land(&args, env)?,
        Command::Queue(args) => ok(integrate::queue(&args, env))?,
        Command::Rebase(args) => ok(integrate::rebase(&args, env))?,
        Command::Reopen(args) => ok(integrate::reopen(&args, env))?,
        Command::Trust(args) => ok(layers::trust(&args, env))?,
        Command::Gc(args) => ok(layers::gc(&args, env))?,
        Command::EmptyTrash => ok(grafts::empty_trash(env))?,
        Command::Daemon(args) => ok(daemon::run(&args, env))?,
        Command::Mcp => {
            if let Some(root) = &env.root {
                std::env::set_current_dir(root)
                    .with_context(|| format!("entering {}", root.display()))?;
            }
            // Fail early, with a message the client shows, outside a git
            // repository. An unregistered one is fine: graft_init
            // registers it.
            env.require_home()?;
            graft_root::Repo::discover(std::path::Path::new(".")).map_err(|e| match e {
                graft_root::RootError::NotARepository { path } => agent::coded(
                    "not_a_repository",
                    format!("not a git repository: {}", path.display()),
                    Some(
                        "start `graft mcp` inside the repository's working tree, or pass --root PATH"
                            .to_owned(),
                    ),
                ),
                e => e.into(),
            })?;
            let bin = std::env::current_exe().context("finding the graft binary")?;
            let cwd = std::env::current_dir().context("reading the current directory")?;
            graft_mcp::serve_stdio(bin, cwd).map_err(|e| anyhow::anyhow!("MCP server: {e}"))?;
            (Output::default(), ExitCode::SUCCESS)
        }
        Command::Doctor(args) => doctor::run(&args, env)?,
        Command::Fsck(args) => fsck::run(&args, env)?,
        Command::Stats(args) => ok(stats::run(&args, env))?,
        Command::Telemetry(args) => ok(telemetry::run(&args, env))?,
        Command::TelemetrySend => (Output::default(), telemetry::background_send(env)),
    };
    emit(output)?;
    Ok(code)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(e) if e.is::<StdoutClosed>() => ExitCode::from(STDOUT_CLOSED_EXIT),
        Err(e) => {
            // Last-resort error report from the binary itself.
            #[allow(clippy::print_stderr)]
            {
                eprintln!("graft: {}", agent::text(&e));
                // For graft mcp: the same failure, with a code (ADR 0025).
                if agent::is_mcp() {
                    eprintln!("{}", agent::error_json(&e));
                }
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Telemetry's list stays in step with the CLI.
    #[test]
    fn known_commands_match_telemetry_eligible_subcommands() {
        use clap::CommandFactory;
        let public: Vec<String> = Cli::command()
            .get_subcommands()
            .filter(|c| !c.is_hide_set())
            .map(|c| c.get_name().to_owned())
            .filter(|n| !matches!(n.as_str(), "telemetry" | "mcp" | "exec"))
            .collect();
        assert_eq!(public, KNOWN_COMMANDS);
    }

    /// Every CLI subcommand is exposed as an MCP tool, or is listed here
    /// with why it is not: adding a subcommand must make this test fail.
    #[test]
    fn every_subcommand_has_an_mcp_tool_or_a_reason() {
        use clap::CommandFactory;
        use std::collections::BTreeSet;
        let cli: BTreeSet<String> = Cli::command()
            .get_subcommands()
            .map(|c| c.get_name().to_owned())
            .collect();
        let tools: BTreeSet<String> = graft_mcp::tools()
            .iter()
            .filter_map(|t| t.name.strip_prefix("graft_"))
            .map(|n| n.replace('_', "-"))
            .collect();
        let mut covered = tools.clone();
        // `ls` is named `graft_list`, after what it returns.
        covered.insert("ls".to_owned());
        let cli_only: &[(&str, &str)] = &[
            (
                "daemon",
                "starts and stops graftd; tools make the daemon start on demand",
            ),
            ("mcp", "starts this MCP server"),
            (
                "exec",
                "runs a command outside the sandbox; tools use graft_run or graft_path",
            ),
            (
                "__confine",
                "hidden internal: confines a process for graft_run",
            ),
            (
                "__empty-trash",
                "hidden internal: deletes working trees moved aside by prune",
            ),
            (
                "__telemetry-send",
                "hidden internal: sends queued telemetry in the background",
            ),
        ];
        let allowed: BTreeSet<&str> = cli_only.iter().map(|(name, _)| *name).collect();
        for (name, reason) in cli_only {
            assert!(
                cli.contains(*name),
                "CLI-only list names no subcommand {name}"
            );
            assert!(!reason.trim().is_empty(), "{name}: missing reason");
        }
        let missing: Vec<&String> = cli
            .iter()
            .filter(|n| !covered.contains(*n) && !allowed.contains(n.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "subcommands with no MCP tool and no CLI-only reason: {missing:?}"
        );
        for tool in &tools {
            let subcommand = if tool == "list" { "ls" } else { tool.as_str() };
            assert!(
                cli.contains(subcommand),
                "MCP tool graft_{} names no CLI subcommand",
                tool.replace('-', "_")
            );
        }
    }
}
