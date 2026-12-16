//! `graft run`: a command confined to its graft (ADR 0014).
//!
//! The command may write only to the graft, its private temp dir and the
//! approved extra paths. On Linux, `graft run` starts `graft __confine`,
//! which applies Landlock to itself and `exec`s the command; on macOS it
//! starts the command under `sandbox-exec`.

use std::ffi::OsString;
use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, bail};
use graft_blueprint::{BLUEPRINT_FILE, SandboxSpec, expand_home, parse_sandbox};
use graft_core::{CommitId, GraftId, GraftState};
use graft_root::Repo;
use graft_sandbox::Policy;
use graft_store::GraftRecord;

use crate::grafts::{Ctx, daemon, open_named, parse_name};
use crate::{Environment, Output};

/// Arguments for `graft run`.
#[derive(Debug, clap::Args)]
pub(crate) struct RunArgs {
    /// The graft to run in.
    name: String,
    /// Run in this directory instead of the current one. A relative path is
    /// inside the graft; an absolute path must be inside it too, and any
    /// path that leaves the graft is refused.
    #[arg(long, value_name = "DIR")]
    cwd: Option<PathBuf>,
    /// Also allow writes below this absolute path, for this run only.
    #[arg(long, value_name = "PATH")]
    write: Vec<PathBuf>,
    /// Also allow writes to the toolchain caches outside the graft that
    /// compilers and package managers need: on macOS the per-user cache
    /// and temp directories (clang's module cache, xcrun's database) and
    /// `SwiftPM`'s caches; on Linux `$XDG_CACHE_HOME` (`~/.cache`). Other
    /// grafts' runs can write there too, so it is off by default.
    #[arg(long)]
    dev_caches: bool,
    /// The command and its arguments. Without one, your `$SHELL` (else
    /// `/bin/sh`), confined to the graft: start agents this way.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<OsString>,
}

impl RunArgs {
    /// `graft run <name> -- <command>`, for `graft new <name> -- <command>`.
    pub(crate) fn start(name: &str, command: Vec<OsString>) -> Self {
        Self {
            name: name.to_owned(),
            cwd: None,
            write: Vec::new(),
            dev_caches: false,
            command,
        }
    }
}

/// The command to run: the one given, or the user's shell.
fn command_or_shell(command: &[OsString]) -> Vec<OsString> {
    if command.is_empty() {
        vec![
            std::env::var_os("SHELL")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| OsString::from("/bin/sh")),
        ]
    } else {
        command.to_vec()
    }
}

/// Arguments for the hidden `graft __confine` helper (Linux).
#[derive(Debug, clap::Args)]
pub(crate) struct ConfineArgs {
    /// Writable paths.
    #[arg(long)]
    write: Vec<PathBuf>,
    /// Paths that may only be added to.
    #[arg(long)]
    create_only: Vec<PathBuf>,
    /// The command and its arguments.
    #[arg(last = true, required = true)]
    command: Vec<OsString>,
}

/// The `[sandbox]` table of `graft.toml` at `base` (empty if none).
pub(crate) fn sandbox_at(repo: &Repo, base: &CommitId) -> anyhow::Result<SandboxSpec> {
    let Some(text) = repo.read_file_at(base, Path::new(BLUEPRINT_FILE))? else {
        return Ok(SandboxSpec::default());
    };
    let text = String::from_utf8(text).context("graft.toml is not valid UTF-8")?;
    Ok(parse_sandbox(&text, BLUEPRINT_FILE)?)
}

/// The exit code for a finished child: its own, or 128 + the signal.
fn exit_code(status: std::process::ExitStatus) -> ExitCode {
    use std::os::unix::process::ExitStatusExt as _;
    let code = status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Runs a command confined to a graft and returns its exit code.
pub(crate) fn run(args: &RunArgs, env: &Environment) -> anyhow::Result<(Output, ExitCode)> {
    let name = parse_name(&args.name)?;
    let (ctx, record) = open_named(env, &name)?;
    if record.state != GraftState::Live {
        return Err(crate::grafts::needs_live(&ctx, &record, "run commands"));
    }
    crate::grafts::ensure_writable(&record, "run commands")?;
    let mut out = Output::default();
    let mut write = args.write.clone();
    if args.dev_caches {
        write.extend(dev_cache_paths());
    }
    let started = std::time::Instant::now();
    let command = command_or_shell(&args.command);
    let ended = run_in(
        &ctx,
        &record,
        args.cwd.as_deref(),
        &command,
        &mut out,
        Confinement {
            extra_write: &write,
            scratch: None,
            capture: None,
        },
    )?;
    let took = started.elapsed();
    let sandbox = report_sandbox(&ended, &command, started);
    out.warnings.extend(sandbox.note());
    crate::agent::report_run(ended.status, took, &sandbox);
    Ok((out, exit_code(ended.status)))
}

/// How a confined command ended.
pub(crate) struct Ended {
    pub(crate) status: std::process::ExitStatus,
    /// The tag its sandbox denials are logged with, where the platform
    /// logs them.
    tag: Option<String>,
}

/// Writes refused by the sandbox and advice for the run, if any.
#[derive(Debug)]
pub(crate) struct SandboxReport {
    /// Paths the sandbox refused writes to during the run (macOS).
    pub(crate) denied: Vec<String>,
    /// The next step to suggest, if any.
    pub(crate) hint: Option<String>,
    /// The log never showed whether the run's writes were refused, so the
    /// empty list is unknown rather than none.
    unread: bool,
}

impl SandboxReport {
    /// The lines `graft run` prints on stderr.
    fn note(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.unread && self.denied.is_empty() {
            // Printed for every run, unlike `hint`, which an agent reads as
            // advice: a reader of stderr must not take silence for "wrote
            // what it asked for".
            lines.push(
                "the unified log did not show whether a write was refused during this run, so a refused write may be missing here"
                    .to_owned(),
            );
        }
        if !self.denied.is_empty() {
            lines.push(format!(
                "the sandbox refused {} write(s) outside the graft during this run: {}",
                self.denied.len(),
                shown(&self.denied)
            ));
        }
        lines.extend(self.hint.clone());
        lines
    }
}

/// The first few of `paths`, joined.
fn shown(paths: &[String]) -> String {
    const SHOWN: usize = 5;
    let mut s = paths
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() > SHOWN {
        s.push_str(", ...");
    }
    s
}

/// The writable paths `--dev-caches` adds: those that exist.
fn dev_cache_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut paths: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        // clang's module cache and xcrun's database live in these, found
        // with confstr(3), not $TMPDIR.
        for name in ["DARWIN_USER_CACHE_DIR", "DARWIN_USER_TEMP_DIR"] {
            if let Ok(o) = Command::new("/usr/bin/getconf").arg(name).output()
                && o.status.success()
            {
                let dir = String::from_utf8_lossy(&o.stdout).trim().to_owned();
                if dir.starts_with('/') {
                    paths.push(PathBuf::from(dir));
                }
            }
        }
        if let Some(h) = &home {
            for rel in [
                "Library/Caches/org.swift.swiftpm",
                "Library/org.swift.swiftpm",
                ".swiftpm",
                "Library/Developer/Xcode/DerivedData",
            ] {
                paths.push(h.join(rel));
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    match std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        Some(p) if p.is_absolute() => paths.push(p),
        _ => paths.extend(home.map(|h| h.join(".cache"))),
    }
    paths.retain(|p| p.is_dir());
    paths
}

/// Looks for the sandbox's part in a completed run: the writes it denied
/// (macOS logs them, tagged), and a hint for what to do about them.
fn report_sandbox(
    ended: &Ended,
    command: &[OsString],
    started: std::time::Instant,
) -> SandboxReport {
    let logged = ended
        .tag
        .as_deref()
        .map_or(Logged::Read(Vec::new()), |tag| logged_denials(tag, started));
    let unreadable = matches!(logged, Logged::Unreadable);
    let denied = match logged {
        Logged::Read(paths) => paths,
        Logged::Unreadable => Vec::new(),
    };
    let mut hint = if denied.is_empty() {
        None
    } else {
        Some(crate::agent::suggest(
            "if the command needs them, rerun with --write PATH, --dev-caches for toolchain caches, or add them to [sandbox] write in graft.toml",
            "if the command needs them, pass write: [PATH] or dev_caches: true to graft_run, or add them to [sandbox] write in graft.toml",
        ).to_owned())
    };
    if unreadable && !ended.status.success() {
        // A failing run whose log never caught up may have failed on a
        // refused write this report cannot name.
        hint = Some(
            crate::agent::suggest(
                "the unified log did not show whether a write was refused during this run, so a refused write may be missing from this report",
                "the unified log did not show whether a write was refused during this run, so a refused write may be missing from sandbox.denied",
            )
            .to_owned(),
        );
    }
    if cfg!(target_os = "macos") && !ended.status.success() && runs_swiftpm(command) {
        let swift = "SwiftPM sandboxes manifests and plugins itself, which macOS refuses inside graft run's sandbox (`sandbox_apply: Operation not permitted`): pass --disable-sandbox to swift (graft run still confines it), with dev caches allowed";
        hint = Some(match hint {
            Some(h) => format!("{h}; {swift}"),
            None => swift.to_owned(),
        });
    }
    SandboxReport {
        denied,
        hint,
        unread: unreadable,
    }
}

/// Whether `command` runs `SwiftPM`: `swift`, `swift-build` and the like,
/// directly, through `xcrun`, or as a word of a `sh -c` script.
fn runs_swiftpm(command: &[OsString]) -> bool {
    command.iter().any(|arg| {
        arg.to_string_lossy().split_whitespace().any(|word| {
            let base = word.rsplit('/').next().unwrap_or(word);
            base == "swift" || base.starts_with("swift-")
        })
    })
}

/// What the unified log holds for one run's denials.
#[derive(Debug)]
enum Logged {
    /// The log has caught up past the run: every denial it holds for the
    /// run, possibly none.
    Read(Vec<String>),
    /// The log did not record even a denial made after the run, so whether
    /// the run's writes were refused cannot be said.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Unreadable,
}

/// The tag of the denial made after a run, to learn whether the log is
/// recording denials at all. It shares the run's session, without the run
/// tag's prefix, so it never matches as a denial of the run.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn probe_tag(tag: &str) -> String {
    match tag.strip_prefix("graft-run-") {
        Some(session) => format!("graft-probe-{session}"),
        None => format!("graft-probe-{tag}"),
    }
}

/// The longest a run waits for the log to catch up. logd stores a kernel
/// sandbox report seconds after the fact on a loaded machine, up to 11 s
/// observed with a CI runner saturated, and a report it drops never arrives,
/// so this is a bound on the wait, not a promise about the log. A run whose
/// log keeps up pays only until its probe lands.
#[cfg(target_os = "macos")]
const SETTLE: std::time::Duration = std::time::Duration::from_secs(15);

/// How long a run waits when its probe denial could not be made, so there is
/// no way to tell the log has caught up.
#[cfg(target_os = "macos")]
const SETTLE_UNPROBED: std::time::Duration = std::time::Duration::from_secs(3);

/// The writes Seatbelt denied under `tag` since `started`, from the unified
/// log, once the log can be trusted to be current.
///
/// The kernel logs a denial as it happens, but `log show` sees it only once
/// logd has stored it, which on a loaded CI runner takes seconds. Asking a
/// fixed number of times therefore reports "no denials" for a run whose
/// denial was merely late. Instead, a denial is made *after* the run and the
/// log is asked until it holds that one: everything older is stored by then,
/// so the answer can be believed, and an ordinary run pays only until that
/// denial lands.
#[cfg(target_os = "macos")]
fn logged_denials(tag: &str, started: std::time::Instant) -> Logged {
    let probe = probe_tag(tag);
    let probing = emit_probe(&probe);
    let deadline = std::time::Instant::now() + SETTLE;
    let unprobed = std::time::Instant::now() + SETTLE_UNPROBED;
    let mut pause = std::time::Duration::from_millis(120);
    let mut answered = false;
    let mut caught_up = false;
    loop {
        std::thread::sleep(pause);
        // The window is anchored on the run's own start, so no retry can
        // slide it past the denial it is looking for.
        if let Some(ndjson) = ask(&tag_predicate(tag, &probe), started.elapsed()) {
            answered = true;
            caught_up |= mentions_denial(&ndjson, &probe);
            let denied = parse_denials(&ndjson, tag);
            if !denied.is_empty() {
                return Logged::Read(denied);
            }
            if caught_up || (!probing && std::time::Instant::now() >= unprobed) {
                return Logged::Read(Vec::new());
            }
        }
        if std::time::Instant::now() >= deadline {
            // Nothing was answered, or the log never showed a later denial:
            // reporting the run as denial-free would be a guess.
            return Logged::Unreadable;
        }
        pause = (pause * 2).min(std::time::Duration::from_secs(1));
    }
}

#[cfg(not(target_os = "macos"))]
fn logged_denials(tag: &str, started: std::time::Instant) -> Logged {
    let _ = (tag, started);
    Logged::Read(Vec::new())
}

/// The `log show` predicate for a run's denials and its probe.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn tag_predicate(tag: &str, probe: &str) -> String {
    format!("eventMessage CONTAINS \"{tag}\" OR eventMessage CONTAINS \"{probe}\"")
}

/// `log show` over `since` (plus a margin) as ndjson; `None` where the log
/// could not be read, which a busy log store causes and a retry fixes.
#[cfg(target_os = "macos")]
fn ask(predicate: &str, since: std::time::Duration) -> Option<String> {
    let secs = since.as_secs() + 3;
    let out = Command::new("/usr/bin/log")
        .args(["show", "--style", "ndjson", "--last"])
        .arg(format!("{secs}s"))
        .arg("--predicate")
        .arg(predicate)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Makes Seatbelt log one denial under `probe`; false where it could not be
/// made, leaving the log's currency unknown.
#[cfg(target_os = "macos")]
fn emit_probe(probe: &str) -> bool {
    let target = std::env::temp_dir().join(probe);
    let made = graft_sandbox::seatbelt_denial_probe(probe, &target)
        .status()
        .is_ok_and(|status| !status.success());
    let _ = std::fs::remove_file(&target);
    made
}

/// Whether the log holds a denial tagged `probe` (our own `log show`
/// invocations are logged with the probe in their arguments, so the denial
/// itself is what is looked for).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mentions_denial(ndjson: &str, probe: &str) -> bool {
    ndjson.lines().any(|line| {
        serde_json::from_str::<serde_json::Value>(line)
            .ok()
            .and_then(|v| v["eventMessage"].as_str().map(str::to_owned))
            .is_some_and(|msg| msg.contains(probe) && msg.contains(" deny("))
    })
}

/// Denied paths from `log show --style ndjson` lines such as
/// `Sandbox: touch(42) deny(1) file-write-create /a b/c\n<tag>`, unique,
/// in order. Only events carrying `tag` count: the log holds other
/// processes' denials too.
// Only macOS has the log; the parser is unit-tested everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_denials(ndjson: &str, tag: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for line in ndjson.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(msg) = v["eventMessage"].as_str() else {
            continue;
        };
        if !msg.contains(tag) {
            continue;
        }
        let first = msg.lines().next().unwrap_or_default();
        let Some(at) = first.find(" deny(") else {
            continue;
        };
        let rest = &first[at + 1..];
        // `deny(N) <operation> <path>`; the path may contain spaces.
        let mut parts = rest.splitn(3, ' ');
        let (_, op, path) = (parts.next(), parts.next(), parts.next());
        if let (Some(op), Some(path)) = (op, path)
            && op.starts_with("file-write")
            && !paths.iter().any(|p| p == path)
        {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// A graft registered as a git worktree keeps its git state in Root's
/// `.git`: commits need its registration, its own ref namespace and (to
/// add objects to) Root's object store, and nothing else there (ADR 0036).
/// Nothing for other grafts.
fn registered_writes(
    ctx: &Ctx,
    name: &graft_core::GraftName,
    graft_dir: &Path,
) -> anyhow::Result<graft_root::worktree::RegisteredWrites> {
    Ok(match ctx.located.repo.registration(name, graft_dir) {
        Some(admin) => ctx.located.repo.registered_write_paths(name, &admin)?,
        None => graft_root::worktree::RegisteredWrites {
            writable: Vec::new(),
            create_only: Vec::new(),
        },
    })
}

/// The extra writable paths `graft run` and blueprint setup get from the
/// `[sandbox] write` table at the graft's base, refusing any that have not
/// been approved.
pub(crate) fn sandbox_writes(
    ctx: &Ctx,
    record: &GraftRecord,
    out: &mut Output,
) -> anyhow::Result<Vec<PathBuf>> {
    let spec = sandbox_at(&ctx.located.repo, &record.base_commit)?;
    let mut unapproved = Vec::new();
    for p in &spec.write {
        if !ctx
            .located
            .store
            .is_trusted(&graft_root::layer::sandbox_write_hash(p))?
        {
            unapproved.push(p.as_str());
        }
    }
    if !unapproved.is_empty() {
        bail!(
            "graft.toml asks `graft run` to allow writes to paths that have not been approved:\n  {}\n\
             Review them, approve with `graft trust`, then rerun.",
            unapproved.join("\n  ")
        );
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut extra = Vec::new();
    for p in &spec.write {
        if p.starts_with("~/") && home.is_none() {
            bail!("graft.toml's sandbox path {p} needs $HOME, which is not set");
        }
        let path = expand_home(p, home.as_deref().unwrap_or(Path::new("/")));
        if path.exists() {
            extra.push(path);
        } else {
            out.warnings.push(format!(
                "sandbox path {} does not exist, so it stays read-only",
                path.display()
            ));
        }
    }
    Ok(extra)
}

/// What one confined run gets beyond its graft: extra writable paths, a
/// scratch home, and whether its output is captured instead of passed
/// through (`graft compare` reads both sides' output, ADR 0081).
#[derive(Clone, Copy)]
pub(crate) struct Confinement<'a> {
    /// Paths the command may write in addition to its graft.
    pub(crate) extra_write: &'a [PathBuf],
    /// The home and temp directory it gets instead of the operator's.
    pub(crate) scratch: Option<&'a ScratchHome>,
    /// Where to put stdout and stderr; `None` inherits the caller's.
    pub(crate) capture: Option<&'a Path>,
}

/// Runs `command` confined to graft `record`, with its blueprint's
/// environment, and waits for it. Its `extra_write` paths are writable too;
/// `scratch`, when given, is the home and temp directory it gets instead of
/// the operator's home, and is added to what it may write (blueprint setup
/// commands, ADR 0055).
pub(crate) fn run_in(
    ctx: &Ctx,
    record: &GraftRecord,
    cwd: Option<&Path>,
    command: &[OsString],
    out: &mut Output,
    confinement: Confinement<'_>,
) -> anyhow::Result<Ended> {
    let Confinement {
        extra_write,
        scratch,
        capture,
    } = confinement;
    let name = &record.name;
    let mut extra = sandbox_writes(ctx, record, out)?;
    extra.extend(extra_write.iter().cloned());

    // Where the graft is, mounting a virtual one if needed.
    let mut client = if record.backend.is_virtual() {
        Some(daemon(&ctx.home, out)?)
    } else {
        None
    };
    let graft_dir = match &mut client {
        Some(c) => c.mount(&ctx.located.record.id, name)?,
        None => ctx.dir(record),
    };
    let tmp = tmp_dir(&ctx.root_dir(), record.id);
    create_private_dir(&tmp)?;
    let mut writable = vec![graft_dir.clone(), tmp.clone()];
    writable.extend(extra);
    if let Some(home) = scratch {
        writable.push(home.path().to_path_buf());
    }
    let git = registered_writes(ctx, name, &graft_dir)?;
    writable.extend(git.writable);
    let session = GraftId::random()?.to_string();
    let policy = Policy::new(&writable)?
        .with_create_only(&git.create_only)?
        .tagged(&format!("graft-run-{session}"));

    let cwd = started_in(&graft_dir, name, cwd)?;
    let blueprint_env = crate::blueprints::environment(ctx, record, &graft_dir)?;
    let deps = crate::deps::run_env(&graft_dir, std::io::stdin().is_terminal());
    if let Some(note) = deps.note {
        out.warnings.push(note);
    }
    let (program, rest) = command
        .split_first()
        .context("graft run needs a command after --")?;
    let mut cmd = confined(&policy, program, rest)?;
    cmd.current_dir(&cwd).envs(deps.vars).envs(blueprint_env);
    if let Some(home) = scratch {
        // `HOME`, `XDG_*`, `TMPDIR` and the rest point into the scratch
        // area, and `GRAFT_SANDBOX_REAL_HOME` at the operator's home.
        cmd.envs(home.env());
    } else {
        let tmp = &policy.writable()[1];
        cmd.env("TMPDIR", tmp).env("TMP", tmp).env("TEMP", tmp);
    }
    cmd.env("GRAFT_NAME", name.as_str())
        .env("GRAFT_ID", record.id.to_string())
        .env("GRAFT_RUN", &session);

    let actor = format!("run:{session}");
    if let Some(c) = &mut client {
        c.set_actor(&ctx.located.record.id, name, Some(&actor))
            .context("tagging the op log with the run session")?;
    }
    if let Some(path) = capture {
        let file = std::fs::File::create(path)
            .with_context(|| format!("creating the run's output at {}", path.display()))?;
        cmd.stdin(std::process::Stdio::null())
            .stdout(file.try_clone()?)
            .stderr(file);
    }
    tracing::debug!(graft = %name, session, "starting confined command");
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", program.to_string_lossy()))?;
    let status = {
        let _keep_running = graft_sandbox::IgnoreInterrupts::new();
        child.wait().context("waiting for the command")?
    };
    if let Some(c) = &mut client {
        // Writes from the run are journaled under its actor before it goes.
        let _ = c.sync(&ctx.located.record.id, name);
        if let Err(e) = c.set_actor(&ctx.located.record.id, name, None) {
            out.warnings
                .push(format!("could not clear the op log actor {actor}: {e}"));
        }
    }
    Ok(Ended {
        status,
        tag: policy.tag().map(str::to_owned),
    })
}

/// Where the command starts: `--cwd`, resolved inside the graft, or the
/// current directory when it is inside the graft, else the graft's root.
///
/// `--cwd` is relative to the graft, so an agent never needs
/// `sh -c "cd web && ..."` to work in a subdirectory, and a path that leaves
/// the graft is refused rather than run in Root or outside every graft: the
/// files there are not the ones this run may write (ADR 0076).
fn started_in(
    graft_dir: &Path,
    name: &graft_core::GraftName,
    given: Option<&Path>,
) -> anyhow::Result<PathBuf> {
    let root = graft_dir
        .canonicalize()
        .with_context(|| format!("resolving graft {name}'s working tree"))?;
    let Some(given) = given else {
        return Ok(std::env::current_dir()
            .ok()
            .and_then(|d| d.canonicalize().ok())
            .filter(|d| d.starts_with(&root))
            .unwrap_or(root));
    };
    let wanted = if given.is_absolute() {
        given.to_owned()
    } else {
        root.join(given)
    };
    let resolved = wanted.canonicalize().map_err(|e| {
        anyhow::anyhow!(
            "graft run --cwd {}: {} ({e}); paths are relative to graft {name} at {}",
            given.display(),
            if e.kind() == std::io::ErrorKind::NotFound {
                "no such directory in the graft"
            } else {
                "cannot be resolved"
            },
            root.display()
        )
    })?;
    if !resolved.starts_with(&root) {
        bail!(
            "graft run --cwd {}: outside graft {name} ({}); a run only sees the graft",
            given.display(),
            root.display()
        );
    }
    if !resolved.is_dir() {
        bail!("graft run --cwd {}: not a directory", given.display());
    }
    Ok(resolved)
}

/// A writable home and temp area for one scratch run: Integrate's test
/// gate and resolver, a Radar behaviour check (ADR 0053), a layer build or
/// a blueprint's setup commands (ADR 0055).
///
/// It is created under the Root's `tmp/`, outside the checkout the run
/// happens in, and removed when the run ends. A suite that writes its
/// cache, logs or `user://` data under `$HOME`, `$XDG_*` or `$TMPDIR` then
/// works without redirecting them into the tree, where the gate's writes
/// become part of what lands.
pub(crate) struct ScratchHome {
    root: PathBuf,
}

impl ScratchHome {
    /// `base/scratch-<n>/`, with `home/` (and the XDG directories in it),
    /// `tmp/` and `run/` made mode 0700. `base` must exist: the Root's
    /// `tmp/`.
    pub(crate) fn create(base: &Path) -> anyhow::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = base.join(format!("scratch-{}-{nanos}", std::process::id()));
        for dir in [
            "home/.config",
            "home/.cache",
            "home/.local/share",
            "home/.local/state",
            "tmp",
            "run",
        ] {
            create_private_dir(&root.join(dir))?;
        }
        Ok(Self { root })
    }

    /// The scratch area itself, for a command that wants a path inside it.
    pub(crate) fn path(&self) -> &Path {
        &self.root
    }

    /// A subdirectory of the scratch area, made mode 0700.
    pub(crate) fn dir(&self, name: &str) -> anyhow::Result<PathBuf> {
        let dir = self.root.join(name);
        create_private_dir(&dir)?;
        Ok(dir)
    }

    /// The environment a run gets: a home of its own and the temp
    /// directories pointing into it.
    pub(crate) fn env(&self) -> Vec<(OsString, OsString)> {
        let home = self.root.join("home");
        let tmp = self.root.join("tmp");
        let mut env: Vec<(OsString, OsString)> = [
            ("HOME", home.clone()),
            ("XDG_CONFIG_HOME", home.join(".config")),
            ("XDG_CACHE_HOME", home.join(".cache")),
            ("XDG_DATA_HOME", home.join(".local/share")),
            ("XDG_STATE_HOME", home.join(".local/state")),
            ("XDG_RUNTIME_DIR", self.root.join("run")),
            ("TMPDIR", tmp.clone()),
            ("TMP", tmp.clone()),
            ("TEMP", tmp),
            ("GRAFT_SANDBOX_HOME", self.root.clone()),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), v.into_os_string()))
        .collect();
        // `git` reads `$HOME/.gitconfig`; with the home moved, commit
        // identity, `core.excludesFile` and `url.*.insteadOf` would be
        // lost. Keep the user's own file reachable, read-only.
        if std::env::var_os("GIT_CONFIG_GLOBAL").is_none()
            && let Some(real) = std::env::var_os("HOME")
        {
            let gitconfig = Path::new(&real).join(".gitconfig");
            if gitconfig.is_file() {
                env.push((
                    OsString::from("GIT_CONFIG_GLOBAL"),
                    gitconfig.into_os_string(),
                ));
            }
        }
        // The operator's home, for a command that needs to read something
        // in it by path (helping discover a toolchain the moved HOME hid).
        if let Some(real) = std::env::var_os("HOME") {
            env.push((OsString::from("GRAFT_SANDBOX_REAL_HOME"), real));
        }
        env
    }
}

impl Drop for ScratchHome {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.root) {
            tracing::warn!(dir = %self.root.display(), "could not remove scratch home: {e}");
        }
    }
}

/// Runs `script` under `shell` confined to scratch checkout `dir`, with a
/// writable home and `TMPDIR` of its own under `home_base`, `env` on top
/// of the home environment, and a timeout. Returns its exit status
/// (`None`: killed at the timeout) and the last 4,000 bytes of its output.
/// Used by Radar's checks and Integrate's gate and resolver.
pub(crate) fn run_scratch(
    dir: &Path,
    home_base: &Path,
    shell: &Path,
    script: &str,
    env: &[(&str, &str)],
    timeout: std::time::Duration,
) -> anyhow::Result<(Option<std::process::ExitStatus>, String)> {
    let home = ScratchHome::create(home_base)?;
    run_confined(dir, &home, shell, script, env, timeout)
}

/// [`run_scratch`] in a home the caller already made, for a run that
/// needs to put something else there first (`GRAFT_INTEGRATE_INFO`).
pub(crate) fn run_confined(
    dir: &Path,
    home: &ScratchHome,
    shell: &Path,
    script: &str,
    env: &[(&str, &str)],
    timeout: std::time::Duration,
) -> anyhow::Result<(Option<std::process::ExitStatus>, String)> {
    use std::process::Stdio;
    let policy = Policy::new([dir, home.path()])?;
    let log_path = home.path().join("output");
    let log = std::fs::File::create(&log_path)?;
    let command = ["-c", script].map(OsString::from);
    let mut cmd = confined(&policy, &shell.as_os_str().to_owned(), &command)?;
    // The gate, a resolver run or a Radar check has a home of its own, so
    // pnpm would look for its store under that home and find a different
    // one than the tree's markers name (ADR 0084). Nobody can answer its
    // purge prompt here either.
    cmd.current_dir(dir)
        .envs(crate::deps::run_env(dir, false).vars)
        .envs(home.env())
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting `{script}`"))?;
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let output = std::fs::read(&log_path).unwrap_or_default();
    let tail = String::from_utf8_lossy(&output[output.len().saturating_sub(4000)..]).into_owned();
    Ok((status, tail))
}

/// `$GRAFT_HOME/roots/<root-id>/tmp/<graft-id>/`.
pub(crate) fn tmp_dir(root_dir: &Path, id: GraftId) -> PathBuf {
    root_dir.join("tmp").join(id.to_string())
}

pub(crate) fn create_private_dir(dir: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("creating {}", dir.display()))
}

/// The command that runs `program` under `policy` on this platform.
pub(crate) fn confined(
    policy: &Policy,
    program: &OsString,
    args: &[OsString],
) -> anyhow::Result<Command> {
    #[cfg(target_os = "linux")]
    {
        let (mechanism, usable) = graft_sandbox::mechanism();
        if let Err(why) = usable {
            bail!(
                "{}\n({mechanism}: {why})",
                graft_sandbox::SandboxError::Unsupported
            );
        }
        let exe = std::env::current_exe().context("finding the graft binary")?;
        let mut cmd = Command::new(exe);
        cmd.arg("__confine");
        for w in policy.writable() {
            cmd.arg("--write").arg(w);
        }
        for c in policy.create_only() {
            cmd.arg("--create-only").arg(c);
        }
        cmd.arg("--").arg(program).args(args);
        Ok(cmd)
    }
    #[cfg(target_os = "macos")]
    {
        let (mechanism, usable) = graft_sandbox::mechanism();
        if let Err(why) = usable {
            bail!("graft run cannot confine the command ({mechanism}: {why})");
        }
        Ok(graft_sandbox::seatbelt_command(policy, program, args))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (policy, program, args);
        bail!(graft_sandbox::SandboxError::Platform)
    }
}

/// `graft __confine`: restricts this process, then becomes the command.
/// Only returns on failure.
pub(crate) fn confine(args: &ConfineArgs) -> anyhow::Result<ExitCode> {
    use std::os::unix::process::CommandExt as _;
    let policy = Policy::new(&args.write)?.with_create_only(&args.create_only)?;
    match graft_sandbox::confine_self(&policy)? {
        graft_sandbox::Enforcement::Full => {}
        graft_sandbox::Enforcement::Partial { missing } => tracing::warn!(
            "this kernel's Landlock cannot fully enforce the requested write policy; unsupported rights: {missing}"
        ),
    }
    let (program, rest) = args.command.split_first().context("no command")?;
    let err = Command::new(program).args(rest).exec();
    bail!("running {}: {err}", program.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denials_are_parsed_from_the_unified_log() {
        let log = [
            r#"{"eventMessage":"Sandbox: touch(42) deny(1) file-write-create /Users/a/Library/Caches/x y\ngraft-run-t"}"#,
            r#"{"eventMessage":"Sandbox: clang(43) deny(3) file-write-data /var/folders/c0/C/clang/ModuleCache\ngraft-run-t"}"#,
            r#"{"eventMessage":"Sandbox: touch(44) deny(1) file-write-create /Users/a/Library/Caches/x y\ngraft-run-t"}"#,
            r#"{"eventMessage":"Sandbox: cat(45) deny(1) file-read-data /secret\ngraft-run-t"}"#,
            // Another process's denial, and our own query, carry a tag too.
            r#"{"eventMessage":"Sandbox: touch(46) deny(1) file-write-create /tmp/other\ngraft-run-u"}"#,
            r#"{"eventMessage":"Sandbox: touch(47) deny(1) file-write-create /tmp/probe\ngraft-probe-t"}"#,
            r#"{"eventMessage":"log run noninteractively, args: 'log' 'show' '--predicate' 'eventMessage CONTAINS \"graft-run-t\"'"}"#,
            "not json",
        ]
        .join("\n");
        assert_eq!(
            parse_denials(&log, "graft-run-t"),
            [
                "/Users/a/Library/Caches/x y",
                "/var/folders/c0/C/clang/ModuleCache"
            ]
        );
        assert_eq!(parse_denials(&log, "graft-run-v"), Vec::<String>::new());
    }

    #[test]
    fn only_a_probe_denial_shows_the_log_caught_up() {
        let denial = r#"{"eventMessage":"Sandbox: touch(42) deny(1) file-write-create /tmp/p\ngraft-probe-s"}"#;
        // Our own `log show` mentions the probe in its arguments but denies
        // nothing, and a run denial is not the probe's.
        let query = r#"{"eventMessage":"log run noninteractively, args: 'log' 'show' '--predicate' 'eventMessage CONTAINS \"graft-probe-s\"'"}"#;
        let run =
            r#"{"eventMessage":"Sandbox: sh(43) deny(1) file-write-create /home/e\ngraft-run-s"}"#;
        assert!(mentions_denial(denial, "graft-probe-s"));
        assert!(!mentions_denial(query, "graft-probe-s"));
        assert!(!mentions_denial(run, "graft-probe-s"));
        assert_eq!(probe_tag("graft-run-abc"), "graft-probe-abc");
        assert!(!probe_tag("graft-run-abc").contains("graft-run-"));
    }

    #[test]
    fn swiftpm_commands_are_recognised() {
        let cmd = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(runs_swiftpm(&cmd(&["swift", "test"])));
        assert!(runs_swiftpm(&cmd(&["xcrun", "swift-build"])));
        assert!(runs_swiftpm(&cmd(&[
            "sh",
            "-c",
            "cd pkg && /usr/bin/swift test | tail"
        ])));
        assert!(!runs_swiftpm(&cmd(&["cargo", "test", "swiftly"])));
        assert!(!runs_swiftpm(&cmd(&["echo", "swifty"])));
    }
}
