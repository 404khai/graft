//! `graft new`, `ls`, `path`, `status`, `diff` and `prune`.
//!
//! These orchestrate the store (records), the Root (pin refs) and the
//! filesystem backend (working trees). Virtual (FUSE) grafts are mounted
//! by `graftd`, which these commands start on demand (ADR 0007).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use graft_core::{BackendKind, CommitId, GraftHome, GraftName, GraftState};
use graft_daemon::Client;
use graft_fs::{FsBackend, GraftSpec, ReflinkBackend, human_bytes};
use graft_root::graft::{CheckoutStats, EffectiveBase, GraftRepo, diff_stat, unified_diff};
use graft_root::layer::LayerCache;
use graft_root::worktree::{BranchOutcome, BranchPolicy, Layout};
use graft_store::registry::{Located, locate};
use graft_store::{GraftRecord, Store};

use crate::base;
use crate::copy_warning::Gate;
use crate::{Environment, Output};
use crate::{layers, space, timing};

/// Arguments for `graft new`.
#[derive(Debug, clap::Args)]
#[command(after_help = NEW_AFTER_HELP)]
pub(crate) struct NewArgs {
    /// Name of the graft: lowercase letters, digits and hyphens (a dot is
    /// read as a hyphen).
    name: String,
    /// Revision to start from (branch, tag or commit). Defaults to `[new]
    /// from` in config.toml, then Root's HEAD; a graft cut from Root's HEAD
    /// that is not the repository's default branch says so.
    #[arg(long, value_name = "REF")]
    from: Option<String>,
    /// Filesystem backend: `reflink` (a real working tree), or a virtual
    /// tree served by graftd: `fuse` on Linux, `nfs` on macOS. Defaults to
    /// `$GRAFT_FS`, then `fs.backend` in `config.toml`, then `reflink`.
    #[arg(long, value_name = "BACKEND")]
    backend: Option<BackendKind>,
    /// Provision this blueprint of graft.toml: ports, services, env files
    /// and setup commands (see docs/blueprint.md).
    #[arg(long, value_name = "NAME")]
    blueprint: Option<String>,
    /// Show the full output of layer builds as they run (by default only
    /// a failed build's output is shown).
    #[arg(long, short)]
    verbose: bool,
    /// Reflink these git-ignored directories from Root's working tree into
    /// the graft (e.g. `target,web/node_modules`), with no build: a graft
    /// starts with Root's build outputs and dependencies as they are.
    /// Ignored by a `.gitignore` at any depth counts, so a nested build
    /// directory such as `apps/app-mac/.build` works the same as a
    /// top-level `node_modules`, as do `info/exclude` and your global
    /// excludes file. A matching layer is skipped; nested overlaps with
    /// layers are refused. Reflink grafts only.
    #[arg(long, value_name = "PATHS", value_delimiter = ',')]
    clone_ignored: Vec<String>,
    /// Then run this command in the new graft, confined like `graft run`
    /// (e.g. `graft new auth -- claude`). Its exit code is graft's.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<std::ffi::OsString>,
    /// Print JSON: `{name, path, base, base_ref, default_branch: {name,
    /// behind, ahead}, backend, layers: [{path, status, key}], cloned:
    /// [{path, reflinked, copied}], copy: {reason, files, bytes}}`, where
    /// `copy` is present when the tree is copied instead of reflinked.
    #[arg(long)]
    json: bool,
}

/// The line a graft's owner needs at the end of `graft new --help`: how the
/// work leaves the graft.
const NEW_AFTER_HELP: &str = "The graft is done when its work is on a branch: `graft materialize \
<NAME> --branch <BRANCH> --push` commits the graft's files onto that branch of Root and pushes \
it for review. Use `--dry-run` first to see the paths it would write.";

impl NewArgs {
    /// The graft's name as given.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// The command to start in the new graft, if any.
    pub(crate) fn command(&self) -> &[std::ffi::OsString] {
        &self.command
    }

    fn build_output(&self) -> layers::BuildOutput {
        if self.verbose {
            layers::BuildOutput::Stream
        } else {
            layers::BuildOutput::Quiet
        }
    }

    /// `graft new <name> [--backend B]` at Root's HEAD, for commands that
    /// create grafts themselves (`graft plan --apply`).
    pub(crate) fn named(name: String, backend: Option<BackendKind>) -> Self {
        Self {
            name,
            from: None,
            backend,
            blueprint: None,
            verbose: false,
            clone_ignored: Vec::new(),
            command: Vec::new(),
            json: false,
        }
    }
}

/// The `--blueprint` of `graft new`, checked for approval before anything
/// is created.
fn blueprint_for(
    args: &NewArgs,
    located: &Located,
    base: &graft_core::CommitId,
) -> anyhow::Result<Option<graft_blueprint::BlueprintSpec>> {
    let Some(name) = &args.blueprint else {
        return Ok(None);
    };
    let spec = crate::blueprints::spec_at(&located.repo, base, name)?;
    let shell = crate::shell::for_graft(&located.repo, base)?;
    crate::blueprints::check_approved(&located.store, &spec, args.from.as_deref(), &shell)?;
    Ok(Some(spec))
}

/// Arguments for commands that take one graft name.
#[derive(Debug, clap::Args)]
pub(crate) struct NameArgs {
    /// The graft's name.
    name: String,
}

/// Arguments for `graft diff`.
#[derive(Debug, clap::Args)]
pub(crate) struct DiffArgs {
    /// The graft's name. Defaults to the graft containing the current
    /// directory; outside a graft, summarises every live graft as
    /// `--stat` does.
    name: Option<String>,
    /// Show a diffstat instead of the diff: lines added and removed per
    /// file, as `git diff --stat` does.
    #[arg(long)]
    stat: bool,
    /// Show the graft's delta against this revision instead of its recorded
    /// base: what it adds on top of a pristine tree (`graft ref`'s view of
    /// `origin/HEAD`, or any branch, tag or commit).
    #[arg(long, value_name = "REF")]
    against: Option<String>,
}

/// Arguments for `graft path`.
#[derive(Debug, clap::Args)]
pub(crate) struct PathArgs {
    /// The graft's name.
    name: String,
    /// Print JSON: `{name, path}`.
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft status`.
#[derive(Debug, clap::Args)]
pub(crate) struct StatusArgs {
    /// The graft's name. Defaults to the graft containing the current
    /// directory; outside a graft, summarises every graft.
    name: Option<String>,
    /// Print JSON: a list of grafts, each with its changes.
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft ls`.
#[derive(Debug, clap::Args)]
pub(crate) struct LsArgs {
    /// Print JSON: `{root, version, grafts: [{name, path, backend, state,
    /// base, recorded_base, published_on, branch, landing_branch,
    /// landing_branch_source, last_used_at, last_used_source, head, ahead,
    /// ahead_of_recorded, changed, stale, disk_bytes, note, git_worktree}]}`
    /// (`changed` and `disk_bytes` are null when unknown, with the reason in
    /// `note`; see docs/mcp.md). Outside every Root: `{roots: [{id, path,
    /// schema_version, supported_schema_version, standing, written_by,
    /// written_at, error, database}], version}`.
    #[arg(long)]
    json: bool,
    /// Skip measuring disk use, which walks every file (slow for a large
    /// build tree such as `target/`). `disk_bytes` is then null, and
    /// `last_used_at` falls back to the graft's record (its creation or
    /// last state change) instead of the newest file in it.
    #[arg(long)]
    no_disk: bool,
}

/// Arguments for `graft prune`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent command-line flags
#[command(
    after_help = "Examples:\n  graft prune auth\n  graft prune --all --dry-run\n  graft prune auth api --discard --wait"
)]
pub(crate) struct PruneArgs {
    /// The grafts to prune.
    #[arg(required_unless_present = "all")]
    names: Vec<String>,
    /// Every graft of this Root, except ref grafts (read-only views of a
    /// commit, which are cheap and pruned by name).
    #[arg(long, conflicts_with = "names")]
    all: bool,
    /// Prune even if work would be lost: changes in the graft's working
    /// tree that are in no commit (a landed graft's stale tree has one too),
    /// or commits Root does not have, or a process working in it. That work
    /// is discarded, and the process loses its files.
    #[arg(long, visible_alias = "force")]
    discard: bool,
    /// Print JSON: `{name, pruned}` for one graft, `{grafts: [...]}` for
    /// several; `--dry-run` prints what each prune would do.
    #[arg(long)]
    json: bool,
    /// Delete the working tree before returning. By default it is moved
    /// aside at once and deleted in the background (`graft gc` finishes
    /// the job if that is interrupted).
    #[arg(long)]
    wait: bool,
    /// Say what pruning each graft would do, and change nothing: no move
    /// aside, no delete, no record written. Exits non-zero when any graft
    /// could not be pruned.
    #[arg(long)]
    dry_run: bool,
}

impl PruneArgs {
    /// `graft prune <name> --force`, for commands that prune a graft whose
    /// work has landed elsewhere.
    pub(crate) fn forced(name: String) -> Self {
        Self {
            names: vec![name],
            all: false,
            discard: true,
            json: false,
            wait: false,
            dry_run: false,
        }
    }
}

pub(crate) struct Ctx {
    pub(crate) home: GraftHome,
    pub(crate) located: Located,
    pub(crate) backend: ReflinkBackend,
    pub(crate) layers: LayerCache,
}

pub(crate) fn open(env: &Environment) -> anyhow::Result<Ctx> {
    open_at(env, env.start())
}

pub(crate) fn open_at(env: &Environment, start: &Path) -> anyhow::Result<Ctx> {
    let home = env.require_home()?;
    let located = locate(home, start)?;
    crate::schema_note::migrated(&located.store);
    Ok(Ctx::new(home, located))
}

/// The Root and graft a name addresses, wherever the command is run from.
///
/// The graft is looked for in the Root the current directory is in first, so
/// running inside a Root or a graft means that Root. Outside one, or when it
/// has no graft of that name, the registered Roots are searched for one that
/// does, which is what makes `graft path <name>` work from a script that
/// runs outside every repository (ADR 0075). A name several Roots have is
/// refused as ambiguous rather than guessed, and `--root` picks one. A name
/// no Root has is reported as such when there is a registry to search, and
/// with the directory's own error when there is not.
pub(crate) fn open_named(
    env: &Environment,
    name: &GraftName,
) -> anyhow::Result<(Ctx, GraftRecord)> {
    let home = env.require_home()?;
    let mut near = None;
    let mut near_error = None;
    match locate(home, env.start()) {
        Ok(located) => {
            if let Some(record) = located.store.graft(name)? {
                return Ok((Ctx::new(home, located), record));
            }
            near = Some(located);
        }
        Err(e) => near_error = Some(e.into()),
    }
    let mut elsewhere = graft_store::registry::grafts_named(home, name)?;
    if elsewhere.len() > 1 {
        return Err(ambiguous_graft(name, &elsewhere));
    }
    match elsewhere.pop() {
        Some(only) => Ok((Ctx::new(home, only.located), only.graft)),
        // No Root has the graft. With Roots to search, the name is the
        // problem; with none, the directory is (no repository here, or a
        // repository that is not a Root), which is what astray callers hit.
        None if graft_store::registry::list_roots(home)?.is_empty() => {
            Err(near_error.unwrap_or_else(|| not_found(name)))
        }
        // Inside a Root that holds no grafts at all, the name is not a typo
        // of one: the workspace it names was never created, so name creation.
        None => {
            let empty = match &near {
                Some(located) => located
                    .store
                    .grafts()?
                    .iter()
                    .all(|g| g.state == graft_core::GraftState::Pruned),
                None => false,
            };
            Err(if empty {
                no_grafts_yet(name)
            } else {
                not_found(name)
            })
        }
    }
}

/// The Root and graft a prune acts on: the graft [`open_named`] finds, else
/// a record an interrupted prune left marked, so a retried prune finishes.
fn open_prunable(env: &Environment, name: &GraftName) -> anyhow::Result<(Ctx, GraftRecord)> {
    let missing = match open_named(env, name) {
        Ok(found) => return Ok(found),
        Err(e) => e,
    };
    let home = env.require_home()?;
    let local = locate(home, env.start()).ok().map(|l| l.record.id);
    let mut pruned = graft_store::registry::pruned_grafts_named(home, name)?;
    // This directory's Root first: a retried prune acts where it stopped.
    pruned.sort_by_key(|found| Some(found.located.record.id) != local);
    if pruned.len() > 1 {
        return Err(ambiguous_graft(name, &pruned));
    }
    match pruned.pop() {
        Some(only) => Ok((Ctx::new(home, only.located), only.graft)),
        None => Err(missing),
    }
}

/// The error for a name that several Roots use, which `--root` settles.
fn ambiguous_graft(name: &GraftName, found: &[graft_store::registry::NamedGraft]) -> anyhow::Error {
    let mut roots = String::new();
    for f in found {
        let _ = write!(roots, "\n  {}", f.located.record.path.display());
    }
    crate::agent::coded(
        "ambiguous_graft",
        format!("graft {name} exists in {} Roots:{roots}", found.len()),
        Some(
            crate::agent::suggest(
                "pick one with `graft --root <path> <command> <name>`, where <path> is in that Root",
                "pass root: <path> in that Root",
            )
            .to_owned(),
        ),
    )
}

impl Ctx {
    /// A context for `located`, whose Root's backend and layer cache it
    /// addresses.
    pub(crate) fn new(home: &GraftHome, located: Located) -> Self {
        let root_dir = home.root_dir(&located.record.id);
        Self {
            home: home.clone(),
            located,
            backend: ReflinkBackend::new(root_dir.join("mounts")),
            layers: LayerCache::new(root_dir.join("layers")),
        }
    }

    /// `$GRAFT_HOME/roots/<root-id>`.
    pub(crate) fn root_dir(&self) -> std::path::PathBuf {
        self.home.root_dir(&self.located.record.id)
    }

    /// Where graft `record`'s working tree is: the directory it was adopted
    /// in (ADR 0051), else this Root's mounts directory for its name.
    pub(crate) fn dir(&self, record: &GraftRecord) -> std::path::PathBuf {
        record
            .workdir
            .clone()
            .unwrap_or_else(|| self.backend.path(&record.name))
    }
}

pub(crate) fn parse_name(name: &str) -> anyhow::Result<GraftName> {
    Ok(name.parse()?)
}

pub(crate) fn find(store: &Store, name: &GraftName) -> anyhow::Result<GraftRecord> {
    store.graft(name)?.ok_or_else(|| not_found(name))
}

/// The error for a graft name no Root has.
fn not_found(name: &GraftName) -> anyhow::Error {
    crate::agent::coded(
        "not_found",
        format!("no graft named {name}"),
        Some(format!(
            "see {}",
            crate::agent::suggest("`graft ls`", "graft_list")
        )),
    )
}

/// The error for a graft name in a Root that holds no graft yet: nothing is
/// misspelled, the workspace it asks about was never created.
fn no_grafts_yet(name: &GraftName) -> anyhow::Error {
    crate::agent::coded(
        "not_found",
        format!("no graft named {name}"),
        Some(format!(
            "this Root has no grafts yet: {} creates one",
            crate::agent::suggest(
                &format!("`graft new {name}`"),
                &format!("graft_new with name: \"{name}\""),
            )
        )),
    )
}

/// Where a landed graft's delta went: the branch and commit of the newest
/// request that landed it, as the integrate queue recorded them.
pub(crate) struct Landed {
    pub(crate) target: Option<String>,
    pub(crate) commit: Option<String>,
    pub(crate) at: Option<graft_core::Timestamp>,
}

impl Landed {
    /// `" into land at ee8f6fd"`, or empty when the queue has no record.
    fn place(&self) -> Option<String> {
        let target = self.target.as_deref()?;
        Some(match self.commit.as_deref() {
            Some(commit) => format!(" into {target} at {}", short(commit)),
            None => format!(" into {target}"),
        })
    }

    /// `" on 2026-12-16"` for the day it landed.
    fn when(&self) -> Option<String> {
        let at = self.at?.to_string();
        Some(format!(" on {}", at.get(..10)?))
    }
}

/// The landed integration of `record`, when it has one. A graft is only
/// `Integrated` after a request landed, so this is the graft's own record
/// of where its work went; `None` when the queue no longer holds it.
pub(crate) fn landed(ctx: &Ctx, record: &GraftRecord) -> anyhow::Result<Option<Landed>> {
    if record.state != GraftState::Integrated {
        return Ok(None);
    }
    let Some(request) = ctx.located.store.last_landed(record.id)? else {
        return Ok(Some(Landed {
            target: None,
            commit: None,
            at: None,
        }));
    };
    Ok(Some(Landed {
        target: Some(request.target),
        commit: request.commit,
        at: Some(request.updated_at),
    }))
}

/// How a landed graft is picked up again, in the words of the surface the
/// operator is using. `graft reopen` is the supported way (ADR 0052): it
/// makes the graft live on the branch it landed on, so the next
/// `graft integrate` lands only what changed since.
pub(crate) fn continue_landed(name: &str) -> String {
    if crate::agent::is_mcp() {
        format!("call graft_reopen with name: \"{name}\" (or graft_prune to remove it)")
    } else {
        format!("`graft reopen {name}`, or `graft prune {name}` to remove it")
    }
}

/// The refusal of a command that needs a live workspace but got a graft in
/// another state. A landed graft keeps its mount and still looks like a
/// checkout, but nothing done there is integrated again, so handing its
/// path out sends an agent into code that will never land (GRAF-26).
pub(crate) fn needs_live(ctx: &Ctx, record: &GraftRecord, what: &str) -> anyhow::Error {
    let name = &record.name;
    let mut message = format!("graft {name} is {}", record.state);
    let mut hint = None;
    if record.state == GraftState::Integrated {
        let place = landed(ctx, record)
            .ok()
            .flatten()
            .and_then(|l| l.place())
            .unwrap_or_default();
        let _ = write!(
            message,
            "{place}: it has landed, and nothing done in its working tree is integrated again"
        );
        hint = Some(format!(
            "continue it with {}",
            continue_landed(name.as_str())
        ));
    }
    let _ = write!(message, "; only live grafts can {what}");
    crate::agent::coded("graft_not_live", message, hint)
}

/// The refusal of a command that would change a graft, when the graft is a
/// read-only ref graft: a view of one revision is never a workspace
/// (ADR 0081).
///
/// # Errors
///
/// When `record` is a ref graft.
pub(crate) fn ensure_writable(record: &GraftRecord, what: &str) -> anyhow::Result<()> {
    if !record.is_ref() {
        return Ok(());
    }
    let rev = record.reference.as_deref().unwrap_or("a revision");
    Err(crate::agent::coded(
        "graft_read_only",
        format!(
            "graft {} is a read-only view of {rev} at {}, so it cannot {what}",
            record.name,
            record.base_commit.short(12)
        ),
        Some(
            crate::agent::suggest(
                "write in a workspace (`graft new <name>`), or run the same command in both trees with `graft compare <name> -- <command>`",
                "write in a workspace (graft_new), or ask whether the failure is the revision's with graft_compare",
            )
            .to_owned(),
        ),
    ))
}

fn display_base(
    ctx: &Ctx,
    record: &GraftRecord,
    path: &Path,
    warnings: &mut Vec<String>,
) -> EffectiveBase {
    if record.state == GraftState::Created || record.backend.is_virtual() || !path.is_dir() {
        return EffectiveBase::recorded(&record.base_commit);
    }
    match GraftRepo::open(path)
        .and_then(|repo| repo.effective_base(&ctx.located.repo, &record.base_commit))
    {
        Ok(base) => base,
        Err(e) => {
            warnings.push(format!(
                "graft {}: cannot determine published base ({e}); using recorded base",
                record.name
            ));
            EffectiveBase::recorded(&record.base_commit)
        }
    }
}

/// The backend for a new graft: `--backend`, `$GRAFT_FS`, config, default.
fn choose_backend(args: &NewArgs, env: &Environment) -> anyhow::Result<BackendKind> {
    if let Some(b) = args.backend {
        return Ok(b);
    }
    if let Some(v) = std::env::var_os(BackendKind::ENV).filter(|v| !v.is_empty()) {
        let v = v.to_string_lossy();
        return v.parse().with_context(|| format!("${}", BackendKind::ENV));
    }
    Ok(configured_backend(env))
}

/// The backend a new graft gets from `$GRAFT_FS` and `config.toml` alone,
/// which is what `graft init` reports: `reflink`, unless this machine is
/// told to materialise grafts another way.
pub(crate) fn default_backend(env: &Environment) -> BackendKind {
    if let Some(v) = std::env::var_os(BackendKind::ENV).filter(|v| !v.is_empty())
        && let Ok(kind) = v.to_string_lossy().parse()
    {
        return kind;
    }
    configured_backend(env)
}

/// The backend `config.toml` names, or the platform default.
fn configured_backend(env: &Environment) -> BackendKind {
    env.config
        .as_ref()
        .and_then(|c| c.as_ref().ok())
        .and_then(|c| c.fs.backend)
        .unwrap_or_default()
}

/// The ref `graft new` bases a graft on when it is given no `--from`
/// (`[new] from` in `config.toml`, ADR 0073).
pub(crate) fn new_from(env: &Environment) -> Option<&str> {
    env.config
        .as_ref()
        .and_then(|c| c.as_ref().ok())
        .and_then(|c| c.new.from.as_deref())
}

/// Whether new grafts are registered as git worktrees of Root (`[git]
/// worktrees` in `config.toml`, ADR 0036).
pub(crate) fn register_worktrees(env: &Environment) -> bool {
    env.config
        .as_ref()
        .and_then(|c| c.as_ref().ok())
        .is_some_and(|c| c.git.worktrees)
}

/// Registers the new graft `name` at `workdir` as a git worktree of Root
/// when `[git] worktrees` is on (ADR 0036). Returns whether it did, which
/// is what a failed create must undo with [`undo_register`].
pub(crate) fn register_new(
    env: &Environment,
    repo: &graft_root::Repo,
    name: &GraftName,
    workdir: &Path,
    base: &graft_core::CommitId,
    layout: Layout,
    layers: &[&Path],
) -> anyhow::Result<bool> {
    if !register_worktrees(env) {
        return Ok(false);
    }
    if let Some(parent) = workdir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    timing::time("register worktree", || {
        repo.register(name, workdir, base, layout, layers)
    })?;
    Ok(true)
}

/// Undoes [`register_new`] for a create that failed afterwards. When
/// registering was refused (`registered` is false), nothing is touched:
/// the worktree or branch that stood in the way is not this graft's.
pub(crate) fn undo_register(
    repo: &graft_root::Repo,
    name: &GraftName,
    workdir: &Path,
    registered: bool,
) {
    if registered {
        let _ = repo.unregister(name, workdir, BranchPolicy::Delete);
    }
}

/// Removes graft `name`'s git worktree registration, if it has one, and
/// its `graft-live/<name>/live` branch. `checked` means the branch's work was
/// checked by the lost-work check, integrated, or discarded with
/// `--force`; otherwise a branch with commits on no other ref is kept.
pub(crate) fn unregister(
    ctx: &Ctx,
    name: &GraftName,
    checked: bool,
    out: &mut Output,
) -> anyhow::Result<()> {
    let policy = if checked {
        BranchPolicy::Delete
    } else {
        BranchPolicy::KeepIfUnique
    };
    let outcome = ctx
        .located
        .repo
        .unregister(name, &ctx.backend.path(name), policy)
        .with_context(|| format!("removing graft {name}'s git worktree registration"))?;
    if let BranchOutcome::Kept { reason } = outcome {
        out.warnings.push(format!(
            "kept branch {} in Root: {reason}",
            graft_root::worktree::live_branch(name)
        ));
    }
    Ok(())
}

/// Connects to graftd, starting it if needed. A graftd from another
/// version (left running across an upgrade) is restarted when it serves no
/// mounts, which loses nothing; otherwise this warns, since stopping it
/// would unmount grafts in use.
pub(crate) fn daemon(home: &GraftHome, out: &mut Output) -> anyhow::Result<Client> {
    let ours = env!("CARGO_PKG_VERSION");
    let mut client = Client::connect_or_start(home)?;
    let mut ping = client.ping()?;
    if ping.version != ours && client.mounts()?.is_empty() {
        let old = ping.version.clone();
        client.shutdown()?;
        drop(client);
        let _ = Client::wait_until_stopped(home, std::time::Duration::from_secs(10));
        client = Client::connect_or_start(home)?;
        ping = client.ping()?;
        if ping.version == ours {
            tracing::info!(
                old,
                new = ours,
                "restarted an idle graftd from another version"
            );
        }
    }
    if ping.version != ours {
        out.warnings.push(format!(
            "graftd {} is running but this is graft {ours}; stop it with `graft daemon stop` once no grafts are in use",
            ping.version
        ));
    }
    Ok(client)
}

/// Creates a graft.
pub(crate) fn new(args: &NewArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let kind = choose_backend(args, env)?;
    if kind.is_virtual() && !args.clone_ignored.is_empty() {
        return Err(crate::agent::coded(
            "backend_unsupported",
            format!("--clone-ignored needs a reflink graft, not {kind}"),
            Some("drop --clone-ignored, or declare the directory as a layer in graft.toml".into()),
        ));
    }
    let mut out = timing::time("graft new", || {
        if kind.is_virtual() {
            new_virtual(args, env, &name, kind)
        } else {
            new_reflink(args, env, &name)
        }
    })?;
    if let Some(bp) = &args.blueprint
        && let Err(e) = timing::time("provision blueprint", || {
            provision(env, &name, bp, kind, &mut out)
        })
    {
        // Release what was provisioned and remove the graft.
        let undo = prune(&PruneArgs::forced(name.to_string()), env);
        let note = match undo {
            Ok(_) => format!("graft {name} was removed again"),
            Err(u) => format!(
                "removing graft {name} again also failed: {u:#}; run `graft prune {name} --force`"
            ),
        };
        return Err(e.context(format!("provisioning blueprint {bp} ({note})")));
    }
    Ok(out)
}

fn provision(
    env: &Environment,
    name: &GraftName,
    blueprint: &str,
    kind: BackendKind,
    out: &mut Output,
) -> anyhow::Result<()> {
    let mut ctx = open(env)?;
    let record = find(&ctx.located.store, name)?;
    let spec = crate::blueprints::spec_at(&ctx.located.repo, &record.base_commit, blueprint)?;
    let graft_dir = if kind.is_virtual() {
        daemon(&ctx.home, out)?.mount(&ctx.located.record.id, name)?
    } else {
        ctx.backend.path(name)
    };
    crate::blueprints::provision(&mut ctx, &record, &spec, &graft_dir, out)?;
    let _ = writeln!(out.stdout, "  blueprint {blueprint}: provisioned");
    for (k, v) in crate::blueprints::environment(&ctx, &record, &graft_dir)? {
        let v = if crate::blueprints::is_secret(&k) {
            "<redacted>".to_owned()
        } else {
            v
        };
        let _ = writeln!(out.stdout, "    {k}={v}");
    }
    Ok(())
}

/// [`register_new`] for a reflink graft, which has no layers to exclude
/// yet.
fn register_reflink(
    env: &Environment,
    repo: &graft_root::Repo,
    name: &GraftName,
    path: &Path,
    base: &graft_core::CommitId,
) -> anyhow::Result<bool> {
    register_new(env, repo, name, path, base, Layout::Reflink, &[])
}

/// The backend a reflink graft is made with, and what it will cost: a copy
/// is announced before the first file is made, sized from the object store
/// rather than from the walk that would copy it. `None` when it reflinks.
fn announce_copy(
    backend: ReflinkBackend,
    gate: &Gate,
    repo: &graft_root::Repo,
    base: &graft_core::CommitId,
) -> (ReflinkBackend, Option<graft_fs::CopyOutlook>) {
    let outlook = timing::time("size the tree to copy", || backend.copy_outlook(repo, base));
    match &outlook {
        Some(copy) => {
            gate.notice_copy(&copy.reason, copy.files, copy.bytes);
            // Said already: a notice from the cloner for the same tree would
            // only repeat it under `copy_warning = "always"`.
            (backend, outlook)
        }
        None => (backend.notify_copies(gate.notifier(None)), None),
    }
}

/// Creates a reflink graft: a real working tree (ADR 0003).
fn new_reflink(args: &NewArgs, env: &Environment, name: &GraftName) -> anyhow::Result<Output> {
    let Ctx {
        home,
        mut located,
        backend,
        layers: cache,
    } = open(env)?;
    let gate = Gate::new(env, &home.root_dir(&located.record.id));
    let choice = base::Base::resolve(&located.repo, args.from.as_deref(), new_from(env))?;
    let base = choice.commit.clone();
    let (backend, outlook) = announce_copy(backend, &gate, &located.repo, &base);
    let blueprint = blueprint_for(args, &located, &base)?;
    let seeds = check_clone_ignored(&located.record.path, &args.clone_ignored)?;
    let commands = layers::Commands::new(&located.repo, &base, &home.root_dir(&located.record.id))?;
    // Refuse unapproved layer commands before anything is created.
    let planned = timing::time("plan layers", || {
        layers::plan(
            &located.repo,
            &located.store,
            &cache,
            &base,
            args.from.as_deref(),
            blueprint.as_ref().and_then(|b| b.layers.as_deref()),
            &seeds,
            &commands,
        )
    })?;

    // The record reserves the name before any files exist.
    let record = located
        .store
        .create_graft(name, &base, BackendKind::Reflink)?;
    located.store.set_base_ref(record.id, choice.label())?;
    let spec = GraftSpec {
        id: record.id,
        name,
        base: &base,
        read_only: false,
    };
    let mut registered = false;
    let created = timing::time("check out tree", || backend.create(&located.repo, &spec))
        .map_err(anyhow::Error::from)
        .and_then(|report| {
            timing::time("pin base", || located.repo.pin(record.id, &base, name))?;
            registered = register_reflink(env, &located.repo, name, &report.path, &base)?;
            let applied = layers::apply(
                &planned,
                &cache,
                &mut located.store,
                &report.path,
                name,
                record.id,
                Some(&gate),
                args.build_output(),
                &commands,
            )?;
            let cloned = timing::time("clone ignored", || {
                clone_ignored(&located.record.path, &report.path, &seeds, &gate)
            })?;
            Ok((report, applied, cloned))
        });
    let (report, applied, cloned) = match created {
        Ok(created) => created,
        Err(e) => {
            let _ = backend.prune(name, record.id);
            undo_register(&located.repo, name, &backend.path(name), registered);
            let _ = located.repo.unpin(record.id);
            let _ = located.store.delete_graft(record.id);
            return Err(e.context(format!("creating graft {name}")));
        }
    };
    located.store.set_state(record.id, GraftState::Live)?;

    let mut out = Output::default();
    let c = &report.checkout;
    let _ = writeln!(
        out.stdout,
        "Created graft {name} at {} (base {})",
        report.path.display(),
        base.short(7)
    );
    report_checkout(&report.clone, c, &mut out);
    report_layers(&applied, &mut out);
    report_cloned(&cloned, &mut out);
    out.warnings.extend(choice.warning(name));
    warn_space_in_path(&report.path, &mut out);
    warn_collisions(&c.collisions, &mut out);
    Ok(out.json_if(args.json, || {
        let mut v = created_json(name, &report.path, &choice, BackendKind::Reflink, &applied);
        add_tree_json(&mut v, &report.clone, &cloned);
        add_checkout_json(&mut v, &report.checkout);
        if let Some(copy) = &outlook {
            v["copy"] = serde_json::json!({
                "reason": copy.reason,
                "files": copy.files,
                "bytes": copy.bytes,
            });
        }
        v
    }))
}

/// The lines saying how a new graft's tree was produced and how big it is.
fn report_checkout(clone: &graft_fs::CloneReport, stats: &CheckoutStats, out: &mut Output) {
    let _ = writeln!(
        out.stdout,
        "  {} files reflinked, {} copied, {} written from git objects",
        clone.reflinked, clone.copied, stats.written
    );
    let _ = writeln!(
        out.stdout,
        "  working tree: {}, {}",
        tree_files(stats),
        human_bytes(stats.bytes)
    );
}

/// `stats`' file count as people read it: the regular files, plus the
/// symbolic links when there are any (they have no size of their own worth
/// counting).
fn tree_files(stats: &CheckoutStats) -> String {
    let files = stats.cloned + stats.written;
    let count = |n: u64, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let mut text = count(files, "file");
    if stats.symlinks > 0 {
        text.push_str(" and ");
        text.push_str(&count(stats.symlinks, "symbolic link"));
    }
    if stats.submodules > 0 {
        text.push_str(" and ");
        text.push_str(&count(stats.submodules, "submodule"));
    }
    text
}

/// One warning when the graft's path contains a space: some build tools
/// (Chromium's Rust build wrapper among them) reject paths with spaces, and
/// moving to a `$GRAFT_HOME` without one is the way out.
fn warn_space_in_path(path: &Path, out: &mut Output) {
    if path.to_string_lossy().contains(' ') {
        out.warnings.push(
            "this graft's path contains a space; some build tools reject paths with spaces, so set GRAFT_HOME to a path without one".to_owned(),
        );
    }
}

/// One warning for the paths a case-insensitive filesystem could not hold.
fn warn_collisions(collisions: &[String], out: &mut Output) {
    if collisions.is_empty() {
        return;
    }
    let shown: Vec<_> = collisions.iter().take(5).map(String::as_str).collect();
    out.warnings.push(format!(
        "{} paths collide on this case-insensitive filesystem and were not checked out: {}{}",
        collisions.len(),
        shown.join(", "),
        if collisions.len() > shown.len() {
            ", ..."
        } else {
            ""
        }
    ));
}

/// A git-ignored directory `--clone-ignored` brought in from Root.
struct Cloned {
    path: std::path::PathBuf,
    reflinked: u64,
    copied: u64,
    bytes: u64,
}

/// One line per cloned directory. A copied one was warned about as the
/// copy started ([`Gate::notifier`]).
fn report_cloned(cloned: &[Cloned], out: &mut Output) {
    for c in cloned {
        let _ = writeln!(
            out.stdout,
            "  {} cloned from Root: {} files reflinked, {} copied ({})",
            c.path.display(),
            c.reflinked,
            c.copied,
            human_bytes(c.bytes)
        );
    }
}

/// Adds a reflink graft's tree counts and cloned directories to its
/// `graft new --json` object.
fn add_tree_json(v: &mut serde_json::Value, clone: &graft_fs::CloneReport, cloned: &[Cloned]) {
    v["reflinked"] = clone.reflinked.into();
    v["copied"] = clone.copied.into();
    v["cloned"] = cloned_json(cloned);
}

/// Adds the size of the tree `graft new` checked out to its JSON object.
fn add_checkout_json(v: &mut serde_json::Value, stats: &CheckoutStats) {
    v["tree"] = serde_json::json!({
        "files": stats.cloned + stats.written,
        "symlinks": stats.symlinks,
        "submodules": stats.submodules,
        "bytes": stats.bytes,
    });
}

fn cloned_json(cloned: &[Cloned]) -> serde_json::Value {
    cloned
        .iter()
        .map(|c| {
            serde_json::json!({
                "path": c.path,
                "reflinked": c.reflinked,
                "copied": c.copied,
                "bytes": c.bytes,
            })
        })
        .collect()
}

/// Checks `--clone-ignored` before anything is created: each path is
/// relative with plain components, a real directory in Root's working
/// tree (not reached through a symlink), ignored by git there, and not
/// inside another one.
pub(crate) fn check_clone_ignored(
    root: &Path,
    raw: &[String],
) -> anyhow::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for r in raw {
        let p = graft_blueprint::safe_relative(r.trim_end_matches('/'))
            .map_err(|why| anyhow::anyhow!("--clone-ignored {r}: the path {why}"))?;
        paths.push(p);
    }
    if paths.is_empty() {
        return Ok(paths);
    }
    let top = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    for p in &paths {
        let src = root.join(p);
        let meta = std::fs::symlink_metadata(&src).with_context(|| {
            format!(
                "--clone-ignored {}: not in Root's working tree",
                p.display()
            )
        })?;
        if !meta.is_dir() {
            bail!("--clone-ignored {}: not a directory in Root", p.display());
        }
        if src.canonicalize()? != top.join(p) {
            bail!(
                "--clone-ignored {}: reached through a symlink in Root",
                p.display()
            );
        }
        if let Some(outer) = paths.iter().find(|o| *o != p && p.starts_with(o)) {
            bail!(
                "--clone-ignored {}: inside {}, which is already cloned",
                p.display(),
                outer.display()
            );
        }
    }
    // A child probe makes every real component a directory for git's
    // matching, so dir-only patterns such as `/target/` apply.
    let probes: Vec<_> = paths.iter().map(|p| p.join(".graft-probe")).collect();
    let ignored = GraftRepo::open(root)?.ignored(&probes)?;
    for (p, probe) in paths.iter().zip(&probes) {
        if !ignored.contains(probe) {
            bail!(
                "--clone-ignored {}: not ignored by git in Root; its tracked files are in the graft already",
                p.display()
            );
        }
    }
    Ok(paths)
}

/// Reflinks each checked path from Root into the new graft at `graft`.
fn clone_ignored(
    root: &Path,
    graft: &Path,
    paths: &[std::path::PathBuf],
    gate: &Gate,
) -> anyhow::Result<Vec<Cloned>> {
    let mut out = Vec::new();
    for p in paths {
        let dst = graft.join(p);
        if std::fs::symlink_metadata(&dst).is_ok() {
            bail!("--clone-ignored {}: already in the graft", p.display());
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let cloner =
            graft_fs::ReflinkCloner::new().notify(gate.notifier(Some(p.display().to_string())));
        graft_fs::clone_tree(&root.join(p), &dst, &cloner)
            .with_context(|| format!("cloning {} from Root", p.display()))?;
        let r = cloner.report();
        out.push(Cloned {
            path: p.clone(),
            reflinked: r.reflinked,
            copied: r.copied,
            bytes: r.bytes,
        });
    }
    Ok(out)
}

/// Creates a FUSE graft: a record, a pin and layer references, then graftd
/// mounts it. No files are written, whatever the size of the repo.
fn new_virtual(
    args: &NewArgs,
    env: &Environment,
    name: &GraftName,
    kind: BackendKind,
) -> anyhow::Result<Output> {
    let Ctx {
        home,
        mut located,
        backend,
        layers: cache,
    } = open(env)?;
    let choice = base::Base::resolve(&located.repo, args.from.as_deref(), new_from(env))?;
    let base = choice.commit.clone();
    let blueprint = blueprint_for(args, &located, &base)?;
    let commands = layers::Commands::new(&located.repo, &base, &home.root_dir(&located.record.id))?;
    let planned = timing::time("plan layers", || {
        layers::plan(
            &located.repo,
            &located.store,
            &cache,
            &base,
            args.from.as_deref(),
            blueprint.as_ref().and_then(|b| b.layers.as_deref()),
            &[],
            &commands,
        )
    })?;
    let mut out = Output::default();
    // Reach graftd before recording anything, so an unsupported platform
    // leaves nothing behind.
    let was_running = Client::connect(&home).is_ok();
    let mut client = timing::time("reach graftd", || daemon(&home, &mut out))?;
    let record = located.store.create_graft(name, &base, kind)?;
    located.store.set_base_ref(record.id, choice.label())?;
    // Layers that are not cached yet are built in a throwaway reflink
    // checkout of the same base (ADR 0006).
    let builder = ReflinkBackend::new(backend.mounts().join(".layer-build"));
    let mut registered = false;
    let created = (|| -> anyhow::Result<_> {
        located.repo.pin(record.id, &base, name)?;
        let applied = if layers::needs_build(&planned, &cache) {
            build_in_scratch_tree(
                &mut located,
                &cache,
                &builder,
                &planned,
                &commands,
                name,
                record.id,
                &base,
                args.build_output(),
            )?
        } else {
            layers::apply(
                &planned,
                &cache,
                &mut located.store,
                &backend.path(name),
                name,
                record.id,
                None,
                args.build_output(),
                &commands,
            )?
        };
        let layer_paths: Vec<&Path> = applied.iter().map(|a| a.path.as_path()).collect();
        registered = register_new(
            env,
            &located.repo,
            name,
            &backend.path(name),
            &base,
            Layout::Virtual,
            &layer_paths,
        )?;
        Ok((
            timing::time("mount", || client.mount(&located.record.id, name))?,
            applied,
        ))
    })();
    let (path, applied) = match created {
        Ok(c) => c,
        Err(e) => {
            let _ = client.unmount(&located.record.id, name);
            let _ = std::fs::remove_dir(backend.path(name));
            let _ = builder.prune(name, record.id);
            undo_register(&located.repo, name, &backend.path(name), registered);
            let _ = located.repo.unpin(record.id);
            let _ = located.store.delete_graft(record.id);
            // A graftd this command started for nothing is stopped again.
            if !was_running && client.mounts().is_ok_and(|m| m.is_empty()) {
                let _ = client.shutdown();
            }
            return Err(e.context(format!("creating graft {name}")));
        }
    };
    located.store.set_state(record.id, GraftState::Live)?;
    let _ = writeln!(
        out.stdout,
        "Created graft {name} at {} (base {}, virtual: served by graftd)",
        path.display(),
        base.short(7)
    );
    report_layers(&applied, &mut out);
    out.warnings.extend(choice.warning(name));
    warn_space_in_path(&path, &mut out);
    Ok(out.json_if(args.json, || {
        created_json(name, &path, &choice, kind, &applied)
    }))
}

/// `graft new --json`.
/// Builds the layers a virtual graft needs in a throwaway reflink checkout
/// of the same base (ADR 0006), then removes the checkout.
#[allow(clippy::too_many_arguments)] // the graft, its base and how to build
pub(crate) fn build_in_scratch_tree(
    located: &mut Located,
    cache: &graft_root::layer::LayerCache,
    builder: &ReflinkBackend,
    planned: &[layers::Planned],
    commands: &layers::Commands,
    name: &GraftName,
    id: graft_core::GraftId,
    base: &graft_core::CommitId,
    output: layers::BuildOutput,
) -> anyhow::Result<Vec<layers::Applied>> {
    let spec = GraftSpec {
        id,
        name,
        base,
        read_only: false,
    };
    let scratch = timing::time("check out scratch tree", || {
        builder.create(&located.repo, &spec)
    })?;
    let applied = layers::apply(
        planned,
        cache,
        &mut located.store,
        &scratch.path,
        name,
        id,
        None,
        output,
        commands,
    );
    timing::time("remove scratch tree", || builder.prune(name, id))?;
    applied
}

fn created_json(
    name: &GraftName,
    path: &Path,
    base: &base::Base,
    backend: BackendKind,
    applied: &[layers::Applied],
) -> serde_json::Value {
    serde_json::json!({
        "name": name.as_str(),
        "path": path,
        "base": base.commit.as_str(),
        "base_ref": base.label(),
        "default_branch": base.against.as_ref().map(base::Against::json),
        "backend": backend.to_string(),
        "layers": applied
            .iter()
            .map(|l| serde_json::json!({
                "path": l.path,
                "status": if l.built { "built" } else { "reused" },
                "key": l.key.to_string(),
            }))
            .collect::<Vec<_>>(),
    })
}

/// One line per layer of a new graft, and a warning for each one copied.
fn report_layers(applied: &[layers::Applied], out: &mut Output) {
    for layer in applied {
        let how = if layer.built { "built" } else { "reused" };
        let _ = writeln!(
            out.stdout,
            "  layer {}: {how} ({})",
            layer.path.display(),
            &layer.key.to_string()[..12]
        );
    }
}

/// What `graft ls` measured about one graft: changed files, unshared disk
/// bytes and the newest write in its working tree, or why any is unknown.
#[derive(Default)]
struct Measure {
    changed: Option<usize>,
    disk: Option<u64>,
    /// What an independent copy of the graft's tree would occupy: allocated
    /// bytes, shared blocks included. `disk` is the part of that which no
    /// other file shares.
    full_copy: Option<u64>,
    /// The newest modification time in the graft's working tree, when the
    /// walk that measured its disk saw one.
    newest_write: Option<graft_core::Timestamp>,
    note: Option<String>,
}

/// What `graft ls` shows for one graft: changed files and unshared disk
/// bytes, or why either is unknown.
fn measure(
    ctx: &Ctx,
    g: &GraftRecord,
    base: &CommitId,
    path: &std::path::Path,
    mounted: &[GraftName],
    want_disk: bool,
    warnings: &mut Vec<String>,
) -> Measure {
    if g.state == GraftState::Created {
        return Measure {
            note: Some("creating".to_owned()),
            ..Measure::default()
        };
    }
    let Ctx { home, located, .. } = ctx;
    if g.backend.is_virtual() {
        if mounted.contains(&g.name) {
            let root_dir = ctx.root_dir();
            let changed = crate::virtual_grafts::diffs(home, located, &root_dir, path, g, warnings)
                .map(|d| d.len())
                .map_err(|e| format!("error: {e:#}"));
            let disk = if want_disk {
                crate::virtual_grafts::disk(located, &root_dir, g).map(Some)
            } else {
                Ok(None)
            }
            .map_err(|e| format!("error: {e:#}"));
            let note = changed.as_ref().err().or(disk.as_ref().err()).cloned();
            Measure {
                changed: changed.ok(),
                disk: disk.ok().flatten(),
                // Nothing is materialised, so there is no tree to measure
                // against a copy.
                full_copy: None,
                // A virtual graft's writes are journaled, not stamped on
                // files: `last_use` reads the op log for those.
                newest_write: None,
                note,
            }
        } else {
            Measure {
                note: Some("unmounted".to_owned()),
                ..Measure::default()
            }
        }
    } else if path.is_dir() {
        let changed = GraftRepo::open(path)
            .and_then(|repo| repo.changes_since(base))
            .map(|c| c.len())
            .map_err(|e| format!("error: {e}"));
        // One walk answers both questions: what the tree costs on disk and
        // when it was last written.
        let usage = if want_disk {
            graft_fs::tree_usage(path)
                .map(Some)
                .map_err(|e| format!("error: {e}"))
        } else {
            Ok(None)
        };
        let note = changed.as_ref().err().or(usage.as_ref().err()).cloned();
        let usage = usage.ok().flatten();
        Measure {
            changed: changed.ok(),
            disk: usage.map(|u| u.unshared),
            full_copy: usage.map(|u| u.allocated),
            newest_write: usage
                .and_then(|u| u.newest_write)
                .map(graft_core::Timestamp::from_millis),
            note,
        }
    } else {
        Measure {
            note: Some("missing".to_owned()),
            ..Measure::default()
        }
    }
}

/// `graft ls --json` and `graft status --json`: the Root they describe,
/// this binary's version, and one object per graft.
fn listing_json(
    ctx: &Ctx,
    grafts: Vec<serde_json::Value>,
    second: &[graft_store::registry::SecondRoot],
) -> serde_json::Value {
    serde_json::json!({
        "root": ctx.located.record.path,
        "root_id": ctx.located.record.id.to_string(),
        "second_roots": crate::root::second_roots_json(second),
        "version": env!("CARGO_PKG_VERSION"),
        "grafts": serde_json::Value::Array(grafts),
    })
}

/// Graft `g`'s registration as a git worktree, if any, and its disk use
/// with the registration's (mostly its index, which lives in Root's
/// `.git`; ADR 0036).
fn with_registration(
    repo: &graft_root::Repo,
    g: &GraftRecord,
    path: &Path,
    disk: Option<u64>,
) -> (Option<std::path::PathBuf>, Option<u64>) {
    let registration = repo.registration(&g.name, path);
    let disk = disk.map(|d| {
        d + registration
            .as_deref()
            .map_or(0, graft_root::Repo::registration_bytes)
    });
    (registration, disk)
}

fn mounted_names(ctx: &Ctx, out: &mut Output) -> Vec<GraftName> {
    // Asking graftd also restarts it (and so remounts) after a crash.
    match daemon(&ctx.home, out).and_then(|mut c| Ok(c.mounts()?)) {
        Ok(list) => list
            .into_iter()
            .filter(|m| m.root == ctx.located.record.id.to_string())
            .filter_map(|m| m.graft.parse().ok())
            .collect(),
        Err(e) => {
            out.warnings.push(format!("cannot reach graftd: {e:#}"));
            Vec::new()
        }
    }
}

/// A graft's git HEAD, as `graft ls --json` reports it. Every field is
/// `None` when the graft is still being created, its files are
/// unreachable, or git cannot read them (with a warning).
#[derive(Default)]
struct HeadState {
    /// The branch HEAD is on (`graft/<name>`), or `None` when detached.
    branch: Option<String>,
    /// The commit HEAD resolves to, or `None` when its branch is unborn.
    commit: Option<String>,
    /// Commits in HEAD's ancestry since `base` and since the recorded base.
    ahead: Option<usize>,
    ahead_of_recorded: Option<usize>,
}

fn head_state(
    g: &GraftRecord,
    base: &CommitId,
    path: &Path,
    reachable: bool,
    warnings: &mut Vec<String>,
) -> HeadState {
    if g.state == GraftState::Created || !reachable {
        return HeadState::default();
    }
    let read = || {
        let repo = GraftRepo::open(path)?;
        let head = repo.head()?;
        let ahead = repo.commits_since(base)?;
        let ahead_of_recorded = repo.commits_since(&g.base_commit)?;
        Ok::<_, graft_root::RootError>((head, ahead, ahead_of_recorded))
    };
    match read() {
        Ok((head, ahead, ahead_of_recorded)) => HeadState {
            branch: head
                .branch
                .map(|b| b.strip_prefix("refs/heads/").unwrap_or(&b).to_owned()),
            commit: head.commit.map(|c| c.to_string()),
            ahead: Some(ahead),
            ahead_of_recorded: Some(ahead_of_recorded),
        },
        Err(e) => {
            warnings.push(format!("graft {}: cannot read its HEAD ({e})", g.name));
            HeadState::default()
        }
    }
}

/// The branch a graft's work lands on, and what said so: the branch its
/// work landed on for a landed graft, otherwise the branch it was cut from
/// (ADR 0085). `None` when nothing recorded one, or when the ref it was cut
/// from names no branch (a tag or a commit).
fn landing_branch(ctx: &Ctx, g: &GraftRecord) -> Option<(String, &'static str)> {
    if g.state == GraftState::Integrated
        && let Ok(Some(landed)) = landed(ctx, g)
        && let Some(target) = landed.target
    {
        return Some((target, "landed"));
    }
    let base_ref = g.base_ref.as_deref()?;
    ctx.located.repo.names_branch(base_ref).then(|| {
        (
            base_ref
                .strip_prefix("refs/heads/")
                .or_else(|| base_ref.strip_prefix("refs/remotes/"))
                .unwrap_or(base_ref)
                .to_owned(),
            "base_ref",
        )
    })
}

/// When a graft was last used or written, and what said so: the newest
/// write into its working tree, the newest op log entry for a virtual
/// graft, or its record's own timestamp (its creation, a state change).
///
/// Reads are not tracked: nothing observes an agent reading a graft, so a
/// graft whose files nobody wrote since it was built keeps the time of the
/// build that created them.
fn last_use(
    ctx: &Ctx,
    g: &GraftRecord,
    measured: &Measure,
) -> Option<(graft_core::Timestamp, &'static str)> {
    let mut newest = Some((g.updated_at, "record"));
    let mut consider = |at: Option<graft_core::Timestamp>, source: &'static str| {
        if let Some(at) = at
            && newest.is_none_or(|(seen, _)| at > seen)
        {
            newest = Some((at, source));
        }
    };
    consider(measured.newest_write, "working tree");
    match ctx.located.store.last_op_at(g.id) {
        Ok(at) => consider(at, "op log"),
        Err(e) => tracing::debug!(graft = %g.name, "cannot read op log times: {e:#}"),
    }
    newest
}

/// How long ago `then` was, as `graft ls` shows it: `just now`, `5m ago`,
/// `3h ago`, `2d ago`, `6w ago`, `1y ago`.
fn ago(then: graft_core::Timestamp, now: graft_core::Timestamp) -> String {
    let secs = (now.as_millis() - then.as_millis()).max(0) / 1000;
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        86_400..2_592_000 => format!("{}d ago", secs / 86_400),
        2_592_000..31_536_000 => format!("{}w ago", secs / 604_800),
        _ => format!("{}y ago", secs / 31_536_000),
    }
}

/// One graft's `graft ls` row and `graft ls --json` object.
fn ls_row(
    ctx: &Ctx,
    default: &base::Default,
    g: &GraftRecord,
    mounted: &[GraftName],
    want_disk: bool,
    now: graft_core::Timestamp,
    warnings: &mut Vec<String>,
) -> ([String; 8], serde_json::Value) {
    let path = ctx.dir(g);
    let EffectiveBase {
        commit: base,
        published_on,
    } = display_base(ctx, g, &path, warnings);
    let reachable = if g.backend.is_virtual() {
        mounted.contains(&g.name)
    } else {
        path.is_dir()
    };
    let stale = matches!(g.state, GraftState::Live | GraftState::Integrated) && !reachable;
    let head = head_state(g, &base, &path, reachable, warnings);
    let measured = measure(ctx, g, &base, &path, mounted, want_disk, warnings);
    let (registration, disk) = with_registration(&ctx.located.repo, g, &path, measured.disk);
    let shown = |v: Option<String>| v.or_else(|| measured.note.clone()).unwrap_or_default();
    let branch = landing_branch(ctx, g);
    let last = last_use(ctx, g, &measured);
    // What this graft saves against a full copy of itself: the honest 0% on
    // a filesystem that cannot reflink is the figure an orchestrator needs
    // before spawning ten more.
    let saving = measure_saving(measured.full_copy, disk);
    let row = [
        g.name.to_string(),
        base.short(7).to_owned(),
        g.state.to_string(),
        measured
            .changed
            .map_or_else(|| "-".to_owned(), |c| c.to_string()),
        if want_disk {
            shown(disk.map(human_bytes))
        } else {
            "-".to_owned()
        },
        saving.as_ref().map_or_else(
            || {
                if want_disk {
                    shown(None)
                } else {
                    "-".to_owned()
                }
            },
            |s| format!("{}%", s.percent),
        ),
        branch
            .as_ref()
            .map_or_else(|| "-".to_owned(), |(name, _)| name.clone()),
        last.map_or_else(|| "-".to_owned(), |(at, _)| ago(at, now)),
    ];
    let json = serde_json::json!({
        "name": g.name.as_str(),
        "base": base.as_str(),
        "recorded_base": g.base_commit.as_str(),
        "base_ref": g.base_ref,
        "default_branch": default
            .against(&ctx.located.repo, &base)
            .map(|a| a.json()),
        "published_on": published_on,
        "branch": head.branch,
        "landing_branch": branch.as_ref().map(|(name, _)| name.clone()),
        "landing_branch_source": branch.as_ref().map(|(_, source)| *source),
        "last_used_at": last.map(|(at, _)| at.to_string()),
        "last_used_source": last.map(|(_, source)| source),
        "head": head.commit,
        "ahead": head.ahead,
        "ahead_of_recorded": head.ahead_of_recorded,
        "state": g.state.to_string(),
        "stale": stale,
        "backend": g.backend.to_string(),
        "path": path,
        "changed": measured.changed,
        "disk_bytes": disk,
        "full_copy_bytes": measured.full_copy,
        "saved_bytes": saving.as_ref().map(|s| s.bytes),
        "saved_percent": saving.as_ref().map(|s| s.percent),
        "note": measured
            .note
            .clone()
            .or_else(|| (!want_disk).then(|| "disk not measured".to_owned())),
        "git_worktree": registration.is_some(),
        "adopted": g.workdir.is_some(),
    });
    (row, json)
}

/// What a graft saves against a copy of itself.
struct Saving {
    /// Bytes a full copy would need that this graft does not.
    bytes: u64,
    /// `bytes` as a whole percentage of the full copy.
    percent: u64,
}

/// `bytes` saved against a full copy of `full_copy` that costs `disk`, or
/// `None` when either is unknown. A graft that costs at least as much as a
/// copy saves nothing, which is reported as 0 rather than as an error.
fn measure_saving(full_copy: Option<u64>, disk: Option<u64>) -> Option<Saving> {
    let (full, disk) = (full_copy?, disk?);
    if full == 0 {
        return None;
    }
    let bytes = full.saturating_sub(disk);
    // Whole percent, rounded to nearest, in integer arithmetic so no cast
    // can lose a bit.
    let percent = (bytes.saturating_mul(200).saturating_add(full)) / (full.saturating_mul(2));
    Some(Saving { bytes, percent })
}

/// `graft ls`'s columns, in the order rows carry them.
const HEADINGS: [&str; 8] = [
    "NAME", "BASE", "STATE", "CHANGED", "DISK", "SAVES", "BRANCH", "LAST USE",
];

/// Lists grafts, or the Roots when the directory is in none of them.
pub(crate) fn ls(args: &LsArgs, env: &Environment) -> anyhow::Result<Output> {
    let ctx = match open(env) {
        Ok(ctx) => ctx,
        // Outside every Root there are no grafts to list here, and that is
        // not a failure: the question a script asks `graft ls` from a
        // directory is answered by the Roots `$GRAFT_HOME` records, on
        // stdout and successful, with where it ran and what would make the
        // directory a Root on stderr. `graft doctor` already reports the
        // same registry from any directory and exits 0.
        Err(e) if outside_every_root(&e) => return roots_listing(env, &e, args.json),
        Err(e) => return Err(e),
    };
    let grafts = ctx.located.store.grafts()?;
    let mut out = Output::default();
    // Grafts of two Roots for one repository can never be integrated with
    // each other, and the second Root is easy to create by accident
    // (ADR 0074): say so here, where a person looks first.
    let second =
        graft_store::registry::second_roots(&ctx.home, &ctx.located.repo, ctx.located.record.id)?;
    if let Some(warning) = crate::root::second_roots_warning(&ctx.located.record, &second) {
        out.warnings.push(warning);
    }
    let mounted = if grafts
        .iter()
        .any(|g| g.backend.is_virtual() && g.state != GraftState::Created)
    {
        mounted_names(&ctx, &mut out)
    } else {
        Vec::new()
    };
    let (workspaces, refs): (Vec<_>, Vec<_>) = grafts.into_iter().partition(|g| !g.is_ref());
    let grafts = workspaces;
    if grafts.is_empty() && refs.is_empty() && !args.json {
        let _ = writeln!(
            out.stdout,
            "No grafts. Create one with {}.",
            crate::agent::suggest("`graft new <name>`", "graft_new")
        );
        return Ok(out);
    }
    let default = base::Default::load(&ctx.located.repo);
    let mut listed = Vec::new();
    // A header only when there is something under it: a Root may hold only
    // ref grafts.
    let now = graft_core::Timestamp::now();
    let mut bodies = Vec::new();
    for g in &grafts {
        let (row, json) = ls_row(
            &ctx,
            &default,
            g,
            &mounted,
            !args.no_disk,
            now,
            &mut out.warnings,
        );
        bodies.push(row);
        listed.push(json);
    }
    if args.json {
        let mut json = listing_json(&ctx, listed, &second);
        json["refs"] = serde_json::Value::Array(refs.iter().map(|g| refs_json(&ctx, g)).collect());
        out.json = Some(json);
        return Ok(out);
    }
    // A column only when something is under it: no graft has a branch to
    // land on, or a time it was used, in plenty of Roots.
    let has = |i: usize| bodies.iter().any(|r| r[i] != "-");
    let columns: Vec<usize> = [0, 1, 2, 3, 4, 5, 6, 7]
        .into_iter()
        .filter(|&i| i < 5 || has(i))
        .collect();
    let mut rows = if bodies.is_empty() {
        Vec::new()
    } else {
        vec![
            columns
                .iter()
                .map(|&i| HEADINGS[i].to_owned())
                .collect::<Vec<_>>(),
        ]
    };
    rows.extend(
        bodies
            .iter()
            .map(|r| columns.iter().map(|&i| r[i].clone()).collect::<Vec<_>>()),
    );
    let widths: Vec<usize> = (0..columns.len())
        .map(|i| rows.iter().map(|r| r[i].len()).max().unwrap_or(0))
        .collect();
    for row in rows {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                line.push_str("  ");
            }
            // Numbers and times read right-aligned; names and branches do
            // not.
            let numeric = matches!(columns[i], 3 | 4 | 5 | 7);
            let width = widths[i];
            let _ = if numeric {
                write!(line, "{cell:>width$}")
            } else {
                write!(line, "{cell:<width$}")
            };
        }
        out.stdout.push_str(line.trim_end());
        out.stdout.push('\n');
    }
    print_refs(&ctx, &refs, &mut out.stdout);
    Ok(out)
}

/// Whether `e` is `locate` saying this directory is in no Root: it is in no
/// repository, several Roots are registered below it, or the repository it
/// is in was never registered.
fn outside_every_root(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<graft_store::StoreError>(),
            Some(
                graft_store::StoreError::NoRepositoryHere { .. }
                    | graft_store::StoreError::AmbiguousRoot { .. }
                    | graft_store::StoreError::NotRegistered { .. }
            )
        )
    })
}

/// What `graft ls` reports from outside every Root: each Root `$GRAFT_HOME`
/// records, and why listing grafts here was not the question.
///
/// Every Root's database is read without opening it, so listing the Roots
/// migrates none of them and a Root this build cannot open still appears
/// (ADR 0079), as `graft doctor`'s `roots` section does.
fn roots_listing(env: &Environment, e: &anyhow::Error, json: bool) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let roots = graft_store::inspect_roots(home)?;
    let mut out = Output::default();
    out.notes.push(match roots.len() {
        0 => "not inside a Root; no Root is registered on this machine yet".to_owned(),
        1 => "not inside a Root; listing the 1 Root registered on this machine".to_owned(),
        n => format!("not inside a Root; listing the {n} Roots registered on this machine"),
    });
    // Why this directory is not a Root, and the one step that changes
    // that. Several Roots below it is the one state no refusal words
    // (it already lists them), so it gets its step here.
    out.notes.push(crate::agent::hint_of(e).unwrap_or_else(|| {
        crate::agent::suggest(
            "pick one with `graft ls --root <path>`, or `cd` into it",
            "start graft mcp in the Root it should work on",
        )
        .to_owned()
    }));
    if json {
        let supported = graft_store::SCHEMA_VERSION;
        out.json = Some(serde_json::json!({
            "roots": roots
                .iter()
                .map(|root| serde_json::json!({
                    "id": root.id.map(|id| id.to_string()),
                    "path": root.path.as_ref().map(|p| p.display().to_string()),
                    "schema_version": root.found,
                    "supported_schema_version": supported,
                    "standing": crate::diagnostics::standing(root.found),
                    "written_by": root.written_by(),
                    "written_at": root.writer.as_ref().and_then(|w| w.opened.clone()),
                    "error": root.error,
                    "database": root.database().display().to_string(),
                }))
                .collect::<Vec<_>>(),
            "version": env!("CARGO_PKG_VERSION"),
        }));
        return Ok(out);
    }
    if roots.is_empty() {
        let _ = writeln!(
            out.stdout,
            "No Roots. Register one with {}.",
            crate::agent::suggest("`graft init` inside a git repository", "graft_init")
        );
        return Ok(out);
    }
    // Paths are printed as they are, spaces included, and the columns are
    // aligned by the longest one: `--json` is what a script reads.
    let rows: Vec<(String, String)> = roots
        .iter()
        .map(|root| {
            let path = root.path.as_ref().map_or_else(
                || root.dir.display().to_string(),
                |p| p.display().to_string(),
            );
            let schema = match root.found {
                Some(version) => format!("v{version} {}", crate::diagnostics::standing(root.found)),
                None => "unreadable".to_owned(),
            };
            (path, schema)
        })
        .collect();
    let widths = [
        rows.iter().map(|r| r.0.len()).max().unwrap_or(0).max(5),
        rows.iter().map(|r| r.1.len()).max().unwrap_or(0).max(6),
    ];
    let _ = writeln!(out.stdout, "{:<width$}  SCHEMA", "ROOT", width = widths[0]);
    for (path, schema) in &rows {
        let _ = writeln!(out.stdout, "{path:<width$}  {schema}", width = widths[0]);
    }
    Ok(out)
}

/// One ref graft in `graft ls --json` (ADR 0081).
fn refs_json(ctx: &Ctx, g: &GraftRecord) -> serde_json::Value {
    serde_json::json!({
        "name": g.name.as_str(),
        "ref": g.reference,
        "base": g.base_commit.as_str(),
        "path": ctx.dir(g),
        "read_only": true,
        "overlays": g.overlays,
    })
}

/// The ref grafts, under the graft table: they are views of one revision,
/// not workspaces, so they get their own list (ADR 0081).
fn print_refs(ctx: &Ctx, refs: &[GraftRecord], stdout: &mut String) {
    if refs.is_empty() {
        return;
    }
    stdout.push_str(
        "\nRef grafts are read-only views of one revision, not workspaces; nothing is integrated from them.\n",
    );
    for g in refs {
        let _ = writeln!(
            stdout,
            "  {}  {}@{}  {}",
            g.name,
            g.reference.as_deref().unwrap_or("-"),
            g.base_commit.short(7),
            ctx.dir(g).display()
        );
    }
}

/// Prints a graft's working-tree path. Only a live graft has a working tree
/// worth handing out: a landed graft's mount still exists, but nothing done
/// there is integrated again (GRAF-26, ADR 0057).
pub(crate) fn path(args: &PathArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let (ctx, record) = open_named(env, &name)?;
    if record.state == GraftState::Integrated {
        return Err(needs_live(&ctx, &record, "print a working-tree path"));
    }
    let path = ctx.dir(&record);
    Ok(Output::stdout(format!("{}\n", path.display())).json_if(
        args.json,
        || serde_json::json!({"name": name.to_string(), "path": path}),
    ))
}

/// What `graft status` reports for one graft.
struct StatusView {
    name: String,
    state: String,
    path: std::path::PathBuf,
    base: String,
    recorded_base: String,
    /// The reference that published `base`, when it is not the recorded base.
    published_on: Option<String>,
    /// Where a landed graft's delta went. `Some` for an integrated graft:
    /// it is not live, and `graft status` says so instead of describing a
    /// working tree that will never be integrated again (ADR 0057).
    landed: Option<Landed>,
    committed: Option<usize>,
    uncommitted: Option<usize>,
    /// Commits in HEAD's ancestry since `base` and since `recorded_base`.
    ahead: Option<usize>,
    ahead_of_recorded: Option<usize>,
    /// Paths changed between `recorded_base` and HEAD: what `graft diff`
    /// and `graft integrate` see as committed.
    committed_since_recorded: Option<usize>,
    /// `(code, path)`, e.g. `("M", "src/lib.rs")`.
    changes: Vec<(char, String)>,
    /// Why the changes could not be listed.
    note: Option<&'static str>,
}

fn short(id: &str) -> &str {
    &id[..7.min(id.len())]
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl StatusView {
    /// The committed/uncommitted summary. A graft nobody has committed in
    /// says so rather than reporting zeroes, which read like a failure; with
    /// a base that has moved to HEAD there is nothing to count, and the lines
    /// above already say why.
    fn counts(&self) -> Option<String> {
        let (ahead, committed, uncommitted) = (self.ahead?, self.committed?, self.uncommitted?);
        if self.base != self.recorded_base && committed == 0 && uncommitted == 0 {
            return None;
        }
        let head = if committed > 0 {
            format!(
                "{} committed since base",
                plural(committed, "file", "files")
            )
        } else if ahead == 0 && self.base == self.recorded_base {
            "nothing committed yet".to_owned()
        } else {
            "no files changed since base".to_owned()
        };
        let fresh = ahead == 0 && self.base == self.recorded_base;
        let rest = if uncommitted == 0 && fresh {
            "working tree clean".to_owned()
        } else if uncommitted == 0 {
            "nothing uncommitted".to_owned()
        } else if fresh {
            format!("{} changed vs base", plural(uncommitted, "file", "files"))
        } else {
            format!("{} uncommitted", plural(uncommitted, "file", "files"))
        };
        Some(format!("{head}; {rest}"))
    }

    /// Whether [`Self::counts`] already said nothing changed since base, so
    /// the empty change list needs no second line.
    fn counts_say_nothing_changed(&self) -> bool {
        self.base == self.recorded_base
            && self.ahead == Some(0)
            && self.committed == Some(0)
            && self.uncommitted == Some(0)
    }

    fn text(&self) -> String {
        if let Some(landed) = &self.landed {
            return self.landed_text(landed);
        }
        let base = short(&self.base);
        let recorded = short(&self.recorded_base);
        let mut out = format!(
            "graft {} ({}) at {}, base {base}",
            self.name,
            self.state,
            self.path.display(),
        );
        let advanced = self.base != self.recorded_base;
        if advanced {
            let _ = write!(out, " (recorded {recorded})");
        }
        out.push('\n');
        if advanced {
            let on = self
                .published_on
                .as_deref()
                .map_or_else(String::new, |r| format!(" on {r}"));
            let _ = writeln!(
                out,
                "  base {base}: newest commit of HEAD published{on}; status and ls count changes from it"
            );
            let _ = writeln!(
                out,
                "  recorded base {recorded}: where the graft started; diff, integrate and materialize compare against it"
            );
        }
        if let (Some(ahead), Some(ahead_of_recorded), Some(since_recorded)) = (
            self.ahead,
            self.ahead_of_recorded,
            self.committed_since_recorded,
        ) {
            if advanced {
                let _ = writeln!(
                    out,
                    "  HEAD is {} ahead of base, {} ahead of recorded base ({} committed since it)",
                    plural(ahead, "commit", "commits"),
                    plural(ahead_of_recorded, "commit", "commits"),
                    plural(since_recorded, "path", "paths"),
                );
            } else if ahead > 0 {
                let _ = writeln!(
                    out,
                    "  HEAD is {} ahead of base",
                    plural(ahead, "commit", "commits")
                );
            }
        }
        if let Some(counts) = self.counts() {
            let _ = writeln!(out, "  {counts}");
        }
        if let Some(note) = self.note {
            let _ = writeln!(out, "  {note}");
        } else if self.changes.is_empty() && !self.counts_say_nothing_changed() {
            match self.committed_since_recorded {
                Some(n) if advanced && n > 0 => {
                    let _ = writeln!(
                        out,
                        "  nothing changed since base {base}; `graft diff {}` still shows {} changed since recorded base {recorded}",
                        self.name,
                        plural(n, "path", "paths"),
                    );
                }
                _ => out.push_str("  nothing changed since base\n"),
            }
        }
        for (code, path) in &self.changes {
            let _ = writeln!(out, "  {code} {path}");
        }
        out
    }

    /// The report for a graft that has landed: where its delta went, how to
    /// pick it up again, and what it landed. Its working tree is no longer
    /// a delta, so none of the live counters apply to it.
    fn landed_text(&self, landed: &Landed) -> String {
        let mut out = format!(
            "graft {} ({}) at {}\n",
            self.name,
            self.state,
            self.path.display(),
        );
        let place = landed.place().unwrap_or_default();
        let when = landed.when().unwrap_or_default();
        let _ = writeln!(
            out,
            "  landed{place}{when}; it is not live: its working tree is stale, and nothing done there is integrated again"
        );
        let _ = writeln!(out, "  continue it with {}", continue_landed(&self.name));
        if let Some(note) = self.note {
            let _ = writeln!(out, "  {note}");
        } else if self.changes.is_empty() {
            out.push_str("  nothing changed since its recorded base\n");
        }
        if !self.changes.is_empty() {
            let _ = writeln!(
                out,
                "  what it landed: {}",
                plural(self.changes.len(), "file", "files")
            );
            for (code, path) in &self.changes {
                let _ = writeln!(out, "  {code} {path}");
            }
        }
        if let Some(uncommitted) = self.uncommitted.filter(|n| *n > 0) {
            let _ = writeln!(
                out,
                "  {uncommitted} uncommitted in the stale tree: they are not part of what landed"
            );
        }
        out
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "state": self.state,
            "path": self.path,
            "base": self.base,
            "recorded_base": self.recorded_base,
            "published_on": self.published_on,
            "landed": self.landed.as_ref().map(|l| serde_json::json!({
                "target": l.target,
                "commit": l.commit,
                "at": l.at.map(|at| at.to_string()),
            })),
            "committed": self.committed,
            "uncommitted": self.uncommitted,
            "ahead": self.ahead,
            "ahead_of_recorded": self.ahead_of_recorded,
            "committed_since_recorded": self.committed_since_recorded,
            "changes": self
                .changes
                .iter()
                .map(|(code, path)| serde_json::json!({"kind": code.to_string(), "path": path}))
                .collect::<Vec<_>>(),
            "note": self.note,
        })
    }
}

fn status_one(
    ctx: &Ctx,
    record: &GraftRecord,
    warnings: &mut Vec<String>,
) -> anyhow::Result<StatusView> {
    let path = ctx.dir(record);
    let EffectiveBase {
        commit: base,
        published_on,
    } = display_base(ctx, record, &path, warnings);
    let mut view = StatusView {
        name: record.name.to_string(),
        state: record.state.to_string(),
        path: path.clone(),
        base: base.to_string(),
        recorded_base: record.base_commit.to_string(),
        published_on,
        landed: landed(ctx, record)?,
        committed: None,
        uncommitted: None,
        ahead: None,
        ahead_of_recorded: None,
        committed_since_recorded: None,
        changes: Vec::new(),
        note: None,
    };
    if record.backend.is_virtual() {
        let diffs = crate::virtual_grafts::diffs(
            &ctx.home,
            &ctx.located,
            &ctx.root_dir(),
            &path,
            record,
            warnings,
        )?;
        view.changes = diffs
            .into_iter()
            .map(|d| (d.change.kind.code(), d.change.path.display().to_string()))
            .collect();
        return Ok(view);
    }
    if !path.is_dir() {
        view.note = Some("working tree is missing; `graft prune --force` removes the record");
        return Ok(view);
    }
    if view.landed.is_some() {
        // A landed graft's delta is what it landed: changes against the
        // base it started from, not against the commit that landed it.
        let repo = GraftRepo::open(&path)?;
        view.changes = repo
            .changes_since(&record.base_commit)?
            .into_iter()
            .map(|c| (c.kind.code(), c.path.display().to_string()))
            .collect();
        view.uncommitted = Some(repo.uncommitted_paths()?.len());
        return Ok(view);
    }
    let repo = GraftRepo::open(&path)?;
    view.committed = Some(repo.committed_paths(&base)?);
    view.uncommitted = Some(repo.uncommitted_paths()?.len());
    view.ahead = Some(repo.commits_since(&base)?);
    if base == record.base_commit {
        view.ahead_of_recorded = view.ahead;
        view.committed_since_recorded = view.committed;
    } else {
        view.ahead_of_recorded = Some(repo.commits_since(&record.base_commit)?);
        view.committed_since_recorded = Some(repo.committed_paths(&record.base_commit)?);
    }
    view.changes = repo
        .changes_since(&base)?
        .into_iter()
        .map(|c| (c.kind.code(), c.path.display().to_string()))
        .collect();
    Ok(view)
}

/// Shows what changed in one graft, or summarises all of them.
pub(crate) fn status(args: &StatusArgs, env: &Environment) -> anyhow::Result<Output> {
    let named = match &args.name {
        Some(n) => Some(open_named(env, &parse_name(n)?)?),
        None => None,
    };
    let (ctx, named) = match named {
        Some((ctx, record)) => (ctx, Some(record)),
        None => (open(env)?, None),
    };
    let mut out = Output::default();
    let second =
        graft_store::registry::second_roots(&ctx.home, &ctx.located.repo, ctx.located.record.id)?;
    // A ref graft holds no changes, so it is not in the summary; `graft ls`
    // lists it (ADR 0081).
    let grafts = match named {
        Some(record) => vec![record],
        None => match &ctx.located.inside_graft {
            Some(name) => vec![find(&ctx.located.store, name)?],
            None => ctx
                .located
                .store
                .grafts()?
                .into_iter()
                .filter(|g| !g.is_ref())
                .collect(),
        },
    };
    if grafts.is_empty() {
        return Ok(Output::stdout("No grafts.\n".to_owned())
            .json_if(args.json, || listing_json(&ctx, Vec::new(), &second)));
    }
    // Reaching graftd remounts virtual grafts after a crash.
    if grafts.iter().any(|g| g.backend.is_virtual()) {
        daemon(&ctx.home, &mut out)?;
    }
    let mut views = Vec::new();
    for g in grafts {
        views.push(status_one(&ctx, &g, &mut out.warnings)?);
    }
    out.stdout = views.iter().map(StatusView::text).collect();
    Ok(out.json_if(args.json, || {
        listing_json(&ctx, views.iter().map(StatusView::json).collect(), &second)
    }))
}

/// The changes in one graft against its base, with contents.
fn file_diffs(
    ctx: &Ctx,
    record: &GraftRecord,
    out: &mut Output,
) -> anyhow::Result<Vec<graft_root::graft::FileDiff>> {
    file_diffs_since(ctx, record, &record.base_commit, out)
}

/// `record`'s changes, laid over `since` rather than its recorded base.
fn file_diffs_since(
    ctx: &Ctx,
    record: &GraftRecord,
    since: &CommitId,
    out: &mut Output,
) -> anyhow::Result<Vec<graft_root::graft::FileDiff>> {
    let path = ctx.dir(record);
    if record.backend.is_virtual() {
        return crate::virtual_grafts::diffs_since_commit(
            &ctx.home,
            &ctx.located,
            &ctx.root_dir(),
            &path,
            record,
            since,
            &mut out.warnings,
        );
    }
    Ok(GraftRepo::open(&path)?.diff_since(since)?)
}

/// `diffs` as `git diff --stat` shows them: one line per file, then a
/// summary.
fn diffstat(diffs: &[graft_root::graft::FileDiff]) -> String {
    const BAR: usize = 50;
    let rows: Vec<_> = diffs
        .iter()
        .map(|d| (d.change.path.display().to_string(), diff_stat(d)))
        .collect();
    let width = rows
        .iter()
        .map(|(p, _)| p.chars().count())
        .max()
        .unwrap_or(0);
    let total = |c: Option<(u32, u32)>| c.map_or(0, |(a, r)| u64::from(a) + u64::from(r));
    let most = rows.iter().map(|(_, c)| total(*c)).max().unwrap_or(0);
    let binary = rows.iter().any(|(_, c)| c.is_none());
    let digits = most.to_string().len().max(if binary { 3 } else { 1 });
    let (mut added, mut removed) = (0u64, 0u64);
    let mut text = String::new();
    for (path, counts) in &rows {
        let Some((a, r)) = *counts else {
            let _ = writeln!(text, " {path:<width$} | {:>digits$}", "Bin");
            continue;
        };
        added += u64::from(a);
        removed += u64::from(r);
        let sum = u64::from(a) + u64::from(r);
        let scale = |n: u32| -> usize {
            let n = u64::from(n);
            let scaled = if most > BAR as u64 {
                (n * BAR as u64).div_ceil(most)
            } else {
                n
            };
            usize::try_from(scaled).unwrap_or(BAR)
        };
        let _ = writeln!(
            text,
            " {path:<width$} | {sum:>digits$} {}{}",
            "+".repeat(scale(a)),
            "-".repeat(scale(r))
        );
    }
    let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let _ = write!(
        text,
        " {} changed",
        plural(rows.len() as u64, "file", "files")
    );
    if added > 0 || removed == 0 {
        let _ = write!(text, ", {}(+)", plural(added, "insertion", "insertions"));
    }
    if removed > 0 || added == 0 {
        let _ = write!(text, ", {}(-)", plural(removed, "deletion", "deletions"));
    }
    text.push('\n');
    text
}

/// Prints a unified diff (or a diffstat) of a graft against its base; with
/// no graft named or found from the current directory, a diffstat of every
/// live graft.
pub(crate) fn diff(args: &DiffArgs, env: &Environment) -> anyhow::Result<Output> {
    let named = match &args.name {
        Some(n) => Some(open_named(env, &parse_name(n)?)?),
        None => None,
    };
    let (ctx, named) = match named {
        Some((ctx, record)) => (ctx, Some(record)),
        None => (open(env)?, None),
    };
    if args.against.is_some() && args.name.is_none() {
        bail!("--against compares one graft; name the graft whose delta you want to review");
    }
    let mut out = Output::default();
    // A ref graft holds no changes, so it is not in the summary (ADR 0081).
    let records = match &named {
        Some(record) => vec![record.clone()],
        None => match &ctx.located.inside_graft {
            Some(name) => vec![find(&ctx.located.store, name)?],
            None => ctx
                .located
                .store
                .grafts()?
                .into_iter()
                .filter(|g| g.state == GraftState::Live && !g.is_ref())
                .collect(),
        },
    };
    if records.iter().any(|g| g.backend.is_virtual()) {
        daemon(&ctx.home, &mut out)?;
    }
    let single = named.is_some() || ctx.located.inside_graft.is_some();
    if single {
        let record = &records[0];
        let diffs = if let Some(rev) = &args.against {
            let since = crate::refs::resolve(&ctx, rev)?;
            let base = record.base_commit.short(7);
            out.notes.push(if since == record.base_commit {
                format!(
                    "diff of {} against {rev} at {base}, its recorded base",
                    record.name
                )
            } else {
                format!(
                    "diff of {} against {rev} at {}, not its recorded base {base}",
                    record.name,
                    since.short(7)
                )
            });
            file_diffs_since(&ctx, record, &since, &mut out)?
        } else {
            note_diff_base(&ctx, record, &mut out);
            file_diffs(&ctx, record, &mut out)?
        };
        out.stdout = if args.stat {
            if diffs.is_empty() {
                String::new()
            } else {
                diffstat(&diffs)
            }
        } else {
            diffs.iter().map(unified_diff).collect()
        };
        return Ok(out);
    }
    if records.is_empty() {
        out.stdout.push_str("No live grafts.\n");
        return Ok(out);
    }
    for (i, record) in records.iter().enumerate() {
        if i > 0 {
            out.stdout.push('\n');
        }
        let _ = writeln!(out.stdout, "graft {}", record.name);
        match file_diffs(&ctx, record, &mut out) {
            Ok(diffs) if diffs.is_empty() => out.stdout.push_str(" no changes\n"),
            Ok(diffs) => out.stdout.push_str(&diffstat(&diffs)),
            Err(e) => {
                let _ = writeln!(out.stdout, " cannot diff: {e:#}");
                continue;
            }
        }
        note_diff_base(&ctx, record, &mut out);
    }
    Ok(out)
}

/// Says on stderr that `graft diff` compares `record` against its recorded
/// base, and which base `graft status` counts from when that differs.
fn note_diff_base(ctx: &Ctx, record: &GraftRecord, out: &mut Output) {
    let name = &record.name;
    let recorded = record.base_commit.short(7);
    let mut note =
        format!("diff of {name} against recorded base {recorded}, the base `graft integrate` uses");
    let shown = display_base(ctx, record, &ctx.dir(record), &mut out.warnings);
    if shown.commit != record.base_commit {
        let on = shown
            .published_on
            .map_or_else(String::new, |r| format!(" on {r}"));
        let _ = write!(
            note,
            "; `graft status` counts from base {} (published{on})",
            shown.commit.short(7)
        );
    }
    out.notes.push(note);
}

/// The refusal to prune graft `name`, whose work `why` would be lost, in the
/// words of its state. A landed graft keeps a stale tree that nothing
/// integrates again, so the way to keep that work is `graft reopen` first;
/// an adopted graft's directory is never removed, so only its record goes.
fn would_lose(name: &GraftName, why: &str, record: &GraftRecord) -> anyhow::Error {
    let discard = crate::agent::suggest(
        "rerun with --discard (or --force) to discard it",
        "call graft_prune with force: true and confirm: true to discard it",
    );
    let landed = record.state == GraftState::Integrated;
    let lead = match (&record.workdir, landed) {
        (Some(dir), true) => format!(
            "graft {name} has landed, and the working tree it was adopted in ({}) holds work that pruning would drop from the graft:",
            dir.display()
        ),
        (Some(dir), false) => format!(
            "graft {name} was adopted at {}, and pruning would forget work it holds (its files stay in that directory):",
            dir.display()
        ),
        (None, true) => format!(
            "graft {name} has landed, and its stale working tree holds work that pruning would lose:"
        ),
        (None, false) => format!("graft {name} has work that pruning would lose:"),
    };
    let keep = if landed {
        format!(
            "continue it with `graft reopen {name}`, then land it again with `graft land {name}` (or `graft integrate {name}`); or {discard}"
        )
    } else if record.workdir.is_some() {
        format!(
            "land it with `graft integrate {name}`, which keeps the record; or {discard}, which forgets the graft and leaves its files"
        )
    } else {
        format!(
            "land it with `graft integrate {name}`; or, for a pull request, put it on a branch with `graft materialize {name} --branch <branch> [--push]` (`--append` updates a branch made earlier), after which prune sees the branch has the graft's files; or {discard}"
        )
    };
    crate::agent::coded(
        "work_would_be_lost",
        format!("{lead}\n{}", why.trim_end()),
        Some(keep),
    )
}

/// The processes working inside `dir`, or `None` when the scan could not
/// look (ADR 0077). `skip` holds pids that serve the directory rather than
/// work in it (graftd, for a virtual graft). Not being able to look is not a
/// reason to refuse, but it is a reason not to claim the directory is free,
/// which the warning says.
fn holders(
    name: &GraftName,
    dir: &Path,
    skip: &[u32],
    warnings: &mut Vec<String>,
) -> Option<Vec<crate::processes::Holder>> {
    match crate::processes::inside(dir, skip) {
        crate::processes::Scan::Looked(found) => Some(found),
        crate::processes::Scan::Unsupported(why) => {
            warnings.push(format!(
                "could not check whether a process is working in graft {name} ({why}); nothing was checked"
            ));
            None
        }
    }
}

/// The refusal to prune graft `name` while `found` work inside it. Pruning
/// does not stop them: that is the caller's, or `--discard`'s, decision.
fn in_use(name: &GraftName, found: &[crate::processes::Holder]) -> anyhow::Error {
    const NAMED: usize = 10;
    let mut named = crate::processes::lines(found);
    if found.len() > NAMED {
        named.truncate(NAMED);
        named.push(format!("  and {} more process(es)", found.len() - NAMED));
    }
    let discard = crate::agent::suggest(
        "rerun with --discard (or --force) to remove the graft anyway",
        "call graft_prune with force: true and confirm: true to remove it anyway",
    );
    let one = found.len() == 1;
    let stop = if one { "it" } else { "them" };
    crate::agent::coded(
        "graft_in_use",
        format!(
            "graft {name} is in use: {count} process{es} {is} working in it, and pruning would pull the files {theirs} out from under {stop}:\n{}",
            named.join("\n"),
            count = found.len(),
            es = if one { "" } else { "es" },
            is = if one { "is" } else { "are" },
            theirs = if one { "it" } else { "them" },
        ),
        Some(format!(
            "stop {} and prune again; or {discard}",
            if one { "it" } else { "them" }
        )),
    )
}

/// One line on a commit pruning would lose.
pub(crate) fn describe_lost(lost: &graft_root::graft::Unintegrated) -> String {
    let reference = lost
        .reference
        .strip_prefix("refs/heads/")
        .unwrap_or(&lost.reference);
    if lost.in_root {
        format!(
            "commit {} on {reference} is on no other branch in Root",
            lost.commit.short(7)
        )
    } else {
        format!(
            "commit {} on {reference} is not in Root",
            lost.commit.short(7)
        )
    }
}

/// Work pruning would discard, as the refusal names it: the lines to print,
/// and the same facts kept apart for `--json`.
#[derive(Debug, Default)]
pub(crate) struct Risk {
    /// The lines a refusal prints under its lead.
    pub text: String,
    /// Paths whose changes are in no commit.
    pub files: Vec<PathBuf>,
    /// Commits no other branch holds, each as the refusal words it.
    pub commits: Vec<String>,
}

impl Risk {
    pub(crate) fn found(self) -> Option<Self> {
        (!self.text.is_empty()).then_some(self)
    }
}

/// Why pruning `path` would lose work, if it would.
fn work_at_risk(ctx: &Ctx, path: &Path) -> anyhow::Result<Option<Risk>> {
    let graft = match GraftRepo::open(path) {
        Ok(g) => g,
        Err(e) => {
            return Ok(Some(Risk {
                text: format!("  cannot inspect the graft's repository: {e}\n"),
                ..Risk::default()
            }));
        }
    };
    let mut risk = Risk::default();
    let uncommitted = graft.uncommitted_paths()?;
    if !uncommitted.is_empty() {
        let shown: Vec<_> = uncommitted
            .iter()
            .take(5)
            .map(|p| p.display().to_string())
            .collect();
        let more = uncommitted.len() - shown.len();
        let _ = write!(risk.text, "  uncommitted changes: {}", shown.join(", "));
        if more > 0 {
            let _ = write!(risk.text, " (and {more} more)");
        }
        risk.text.push('\n');
        risk.files = uncommitted;
    }
    for lost in graft.unintegrated(&ctx.located.repo)? {
        let line = describe_lost(&lost);
        let _ = writeln!(risk.text, "  {line}");
        risk.commits.push(line);
    }
    Ok(risk.found())
}

/// Why a landed graft's stale tree holds work pruning would lose, if it
/// does: files whose content its landed commit does not have (what landed
/// is in Root, so it is not lost), and commits made on top of the landed
/// commit.
///
/// A landing that merged the graft into a moved target leaves the graft on
/// its own commit, which Root never took; that is not a loss, so commits are
/// only counted when the landed commit is in HEAD's history.
fn landed_at_risk(path: &Path, landed: &CommitId) -> anyhow::Result<Option<Risk>> {
    use crate::integrate::git;
    let graft = match GraftRepo::open(path) {
        Ok(g) => g,
        Err(e) => {
            return Ok(Some(Risk {
                text: format!("  cannot inspect the graft's repository: {e}\n"),
                ..Risk::default()
            }));
        }
    };
    let uncommitted = graft.uncommitted_paths()?;
    let mut risk = Risk::default();
    let why = &mut risk.text;
    if !uncommitted.is_empty() {
        // `git diff` leaves new files out, so untracked ones count too: the
        // landed commit does not have what the graft just wrote.
        let names = |args: &[&str]| -> anyhow::Result<std::collections::BTreeSet<PathBuf>> {
            Ok(git(path, args)?
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .collect())
        };
        let differing = names(&["diff", "--name-only", "--no-renames", "-z", landed.as_str()])?;
        let untracked = names(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let at_risk: Vec<_> = uncommitted
            .iter()
            .filter(|p| differing.contains(*p) || untracked.contains(*p))
            .collect();
        if !at_risk.is_empty() {
            let shown: Vec<_> = at_risk
                .iter()
                .take(5)
                .map(|p| p.display().to_string())
                .collect();
            let _ = write!(
                why,
                "  uncommitted changes it did not land: {}",
                shown.join(", ")
            );
            if at_risk.len() > shown.len() {
                let _ = write!(why, " (and {} more)", at_risk.len() - shown.len());
            }
            why.push('\n');
        }
        risk.files = at_risk.into_iter().cloned().collect();
    }
    let head = git(path, &["rev-parse", "HEAD"]).unwrap_or_default();
    if head.trim() != landed.as_str()
        && git(
            path,
            &["merge-base", "--is-ancestor", landed.as_str(), "HEAD"],
        )
        .is_ok()
        && let Ok(count) = git(
            path,
            &["rev-list", "--count", &format!("{}..HEAD", landed.as_str())],
        )
    {
        let (is, are) = if count.trim() == "1" {
            ("is", "")
        } else {
            ("are", "s")
        };
        let _ = writeln!(
            why,
            "  {} commit{are} made since it landed: it {is} on no other branch in Root",
            count.trim()
        );
        // The same commits, named, for `--json`.
        risk.commits = git(path, &["rev-list", &format!("{}..HEAD", landed.as_str())])
            .unwrap_or_default()
            .lines()
            .map(|sha| format!("commit {} made since it landed", &sha[..sha.len().min(7)]))
            .collect();
    }
    Ok(risk.found())
}

/// Whether the graft at `path` has work its checked-out files do not hold,
/// so a branch with those files does not save it: staged contents that
/// differ from the file, or commits on branches other than the checked-out
/// one that no remote-tracking branch has.
fn beyond_checkout(ctx: &Ctx, path: &Path) -> anyhow::Result<bool> {
    use crate::integrate::git;
    let names = |args: &[&str]| -> anyhow::Result<std::collections::BTreeSet<String>> {
        Ok(git(path, args)?
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect())
    };
    let staged = names(&["diff", "--cached", "--name-only", "--no-renames", "-z"])?;
    let unstaged = names(&["diff", "--name-only", "--no-renames", "-z"])?;
    if staged.intersection(&unstaged).next().is_some() {
        return Ok(true);
    }
    let graft = GraftRepo::open(path)?;
    for lost in graft.unintegrated(&ctx.located.repo)? {
        let commit = lost.commit.as_str();
        let on_head = git(path, &["merge-base", "--is-ancestor", commit, "HEAD"]).is_ok();
        let pushed =
            || git(path, &["branch", "-r", "--contains", commit]).is_ok_and(|b| !b.is_empty());
        if !on_head && !pushed() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What pruning one graft decided, without changing anything: the same
/// checks, in the same order, that a real prune runs before it writes.
#[derive(Default)]
struct Decision {
    /// Why it must not be pruned: the error a real prune returns, in the
    /// same words.
    refusal: Option<anyhow::Error>,
    /// Its code, for `--json`.
    code: Option<&'static str>,
    /// The processes working in it, when that is the refusal.
    holders: Vec<crate::processes::Holder>,
    /// The work pruning would discard, when that is the refusal.
    risk: Risk,
    /// The branch its work is already on, which pruning keeps.
    saved: Option<String>,
    /// Its working tree, when the caller asked for it.
    usage: Option<space::Usage>,
    /// Why its space could not be measured, when it could not.
    space_note: Option<String>,
    /// What the checks could not look at.
    warnings: Vec<String>,
}

impl Decision {
    fn refuses(&self) -> bool {
        self.refusal.is_some()
    }
}

/// How a prune is being asked: to remove the graft, or for what it would do.
#[derive(Clone, Copy)]
enum Asking {
    /// A real prune: it acts on the decision, so it settles a virtual graft
    /// before reading it and does not pay for measuring space.
    Real,
    /// `--dry-run`: it reports, so it measures the space and leaves every
    /// write to where it was.
    DryRun,
}

impl Asking {
    fn dry_run(self) -> bool {
        matches!(self, Self::DryRun)
    }

    /// Whether it walks the graft's working tree for its space.
    fn measures(self) -> bool {
        self.dry_run()
    }

    /// Whether it flushes a virtual graft's unjournaled writes first, which
    /// a dry run must not do.
    fn settles(self) -> bool {
        !self.dry_run()
    }
}

/// Decides what pruning `record` would do, changing nothing.
fn decide(
    ctx: &Ctx,
    record: &GraftRecord,
    discard: bool,
    asking: Asking,
) -> anyhow::Result<Decision> {
    let mut d = Decision::default();
    let path = ctx.dir(record);
    if record.backend.is_virtual() {
        decide_virtual(ctx, record, discard, asking.settles(), &mut d)?;
    } else {
        // A process working in the tree loses the files under it. An adopted
        // graft's directory is not graft's to delete, so nothing is taken
        // from it (ADR 0077).
        if !discard
            && record.state != GraftState::Pruned
            && record.workdir.is_none()
            && path.is_dir()
            && let Some(found) = holders(&record.name, &path, &[], &mut d.warnings)
            && !found.is_empty()
        {
            d.refusal = Some(in_use(&record.name, &found));
            d.code = Some("graft_in_use");
            d.holders = found;
        }
        // The lost-work check only covers the graft's branch when its working
        // tree is still there to check. An integrated graft's tree is stale,
        // but agents may have written to it after it landed, and an adopted
        // graft's record is what graft would forget, so both are checked too
        // (ADR 0060).
        if !discard && !d.refuses() && record.state != GraftState::Pruned && path.is_dir() {
            let risk = if record.state == GraftState::Integrated {
                landed_at_risk(&path, &since_base(ctx, record)?)?
            } else {
                work_at_risk(ctx, &path)?
            };
            if let Some(risk) = risk {
                // A landed graft's commits are checked by `landed_at_risk`,
                // so only other states ask whether a branch could save the
                // tree.
                if record.state == GraftState::Integrated || !beyond_checkout(ctx, &path)? {
                    d.saved = crate::materialize::saved_on(ctx, record)?;
                }
                if d.saved.is_none() {
                    d.refusal = Some(would_lose(&record.name, &risk.text, record));
                    d.code = Some("work_would_be_lost");
                }
                d.risk = risk;
            }
        }
    }
    if asking.measures() {
        (d.usage, d.space_note) = measure_graft(ctx, record);
    }
    Ok(d)
}

/// The decision for a virtual graft: a process inside its mount, and what
/// its delta holds beyond where it started.
fn decide_virtual(
    ctx: &Ctx,
    record: &GraftRecord,
    discard: bool,
    settle: bool,
    d: &mut Decision,
) -> anyhow::Result<()> {
    let name = &record.name;
    if discard || record.is_ref() || record.state == GraftState::Pruned {
        return Ok(());
    }
    let mount = ctx.backend.path(name);
    // graftd serves the mount and holds it open; it is not a process working
    // in the graft (ADR 0077). Connected to only: deciding a prune must not
    // start graftd.
    let serving: Vec<u32> = graft_daemon::Client::connect(&ctx.home)
        .ok()
        .and_then(|mut client| client.ping().ok())
        .map(|ping| vec![ping.pid])
        .unwrap_or_default();
    if mount.is_dir()
        && let Some(found) = holders(name, &mount, &serving, &mut d.warnings)
        && !found.is_empty()
    {
        d.refusal = Some(in_use(name, &found));
        d.code = Some("graft_in_use");
        d.holders = found;
    }
    if !d.refuses() {
        let since = since_base(ctx, record)?;
        if let Some(risk) = crate::virtual_grafts::work_at_risk(
            &ctx.home,
            &ctx.located,
            &ctx.root_dir(),
            &mount,
            record,
            &since,
            settle,
        )? {
            d.saved = crate::materialize::saved_on(ctx, record)?;
            if d.saved.is_none() {
                d.refusal = Some(would_lose(name, &risk.text, record));
                d.code = Some("work_would_be_lost");
            }
            d.risk = risk;
        }
    }
    Ok(())
}

/// What a graft's working tree holds and how much of it pruning frees, from
/// the same accounting `graft doctor` reports (ADR 0085).
fn measure_graft(ctx: &Ctx, record: &GraftRecord) -> (Option<space::Usage>, Option<String>) {
    if record.backend.is_virtual() {
        // A virtual graft's files are served, not stored: what pruning frees
        // is its delta, which nothing else holds. Its layers are the layer
        // cache's, and doctor counts those apart.
        return match crate::virtual_grafts::disk(&ctx.located, &ctx.root_dir(), record) {
            Ok(bytes) => (
                Some(space::Usage {
                    on_disk: bytes,
                    freed: bytes,
                    shared: 0,
                    newest_write: None,
                }),
                None,
            ),
            Err(e) => (
                None,
                Some(format!("cannot measure graft {}: {e}", record.name)),
            ),
        };
    }
    let path = ctx.dir(record);
    match space::usage(&path) {
        Ok(usage) => (Some(usage), None),
        Err(note) => (None, Some(note)),
    }
}

/// What a prune of several grafts asked for, and what each one answered.
#[derive(Default)]
struct Report {
    /// The grafts that were pruned, or would be.
    pruned: usize,
    /// The grafts that were refused, or would be.
    refused: usize,
    /// Bytes pruning the grafts that would go frees.
    freed: u64,
    /// Of their working trees, the bytes that stay because Root or the
    /// layer cache holds the same blocks.
    shared: u64,
    /// One JSON object per graft, for `--json`.
    grafts: Vec<serde_json::Value>,
}

/// The grafts a prune addresses: the names given, or with `--all` every
/// graft of this Root except the ref grafts, which are read-only views of a
/// commit and cheap to keep.
fn addressed(args: &PruneArgs, env: &Environment) -> anyhow::Result<Vec<GraftName>> {
    if !args.all {
        return args.names.iter().map(|name| parse_name(name)).collect();
    }
    let ctx = open(env)?;
    let mut names = Vec::new();
    for record in ctx.located.store.grafts()? {
        if record.is_ref() || record.state == GraftState::Pruned {
            continue;
        }
        names.push(record.name.clone());
    }
    Ok(names)
}

/// Removes grafts: their working trees, their pin refs in Root and their
/// records. A graft that must not go is reported and the others still go;
/// the exit code says whether every graft addressed was removed. `--dry-run`
/// decides each one and reports the same facts without writing anything.
pub(crate) fn prune(args: &PruneArgs, env: &Environment) -> anyhow::Result<(Output, ExitCode)> {
    let names = addressed(args, env)?;
    let mut out = Output::default();
    if names.is_empty() {
        return Ok((nothing_to_prune(args), ExitCode::SUCCESS));
    }
    // One graft is one answer: its refusal is the command's error, as it has
    // always been. Several grafts are a report, and one refusal does not
    // stop the rest.
    let single = names.len() == 1;
    let mut report = Report::default();
    for name in names {
        prune_addressed(args, env, &name, single, &mut report, &mut out)?;
    }
    if args.dry_run {
        dry_summary(&report, &mut out);
    }
    let code = if report.refused > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    };
    out.json = args
        .json
        .then(|| report_json(&mut report, single, args.dry_run));
    Ok((out, code))
}

/// Pruning one of the grafts a command addressed, recording its decision in
/// `report` and its line in `out`.
fn prune_addressed(
    args: &PruneArgs,
    env: &Environment,
    name: &GraftName,
    single: bool,
    report: &mut Report,
    out: &mut Output,
) -> anyhow::Result<()> {
    let (mut ctx, record) = match open_prunable(env, name) {
        Ok(found) => found,
        Err(e) if single && !args.dry_run => return Err(e),
        Err(e) => {
            report.refused += 1;
            let text = crate::agent::text(&e);
            if args.json {
                report.grafts.push(serde_json::json!({
                    "name": name.as_str(),
                    "decision": "refuse",
                    "code": "no_such_graft",
                    "reason": text,
                }));
            } else {
                let _ = writeln!(out.stdout, "would refuse  {name}: {text}");
            }
            return Ok(());
        }
    };
    let asking = if args.dry_run {
        Asking::DryRun
    } else {
        Asking::Real
    };
    let decision = decide(&ctx, &record, args.discard, asking)?;
    out.warnings.extend(decision.warnings.iter().cloned());
    if args.dry_run {
        report.grafts.push(dry_object(&record, &decision));
        dry_line(&record, &decision, out);
        count(report, &decision);
    } else if let Some(refusal) = decision.refusal {
        if single {
            return Err(refusal);
        }
        report.refused += 1;
        report.grafts.push(serde_json::json!({
            "name": record.name.as_str(),
            "pruned": false,
            "code": decision.code,
            "reason": crate::agent::text(&refusal),
        }));
        out.notes.push(crate::agent::text(&refusal));
    } else {
        prune_one(&mut ctx, &record, &decision, args.wait, out)?;
        report.pruned += 1;
        // `{name, pruned}`, with `saved_on` when its work is safe on a
        // branch and `left_in_place` for an adopted graft.
        let mut v = serde_json::json!({"name": record.name.as_str(), "pruned": true});
        if let Some(branch) = &decision.saved {
            v["saved_on"] = serde_json::json!(branch);
        }
        if let Some(dir) = &record.workdir {
            v["left_in_place"] = serde_json::json!(dir.display().to_string());
        }
        report.grafts.push(v);
    }
    Ok(())
}

/// The answer for `--all` on a Root with nothing to prune.
fn nothing_to_prune(args: &PruneArgs) -> Output {
    let mut out = Output::stdout("No grafts to prune.\n".to_owned());
    out.json = args.json.then(|| {
        if args.dry_run {
            serde_json::json!({
                "dry_run": true,
                "would_prune": 0,
                "refused": 0,
                "freed_bytes": 0,
                "shared_bytes": 0,
                "grafts": [],
            })
        } else {
            serde_json::json!({"pruned": 0, "refused": 0, "grafts": []})
        }
    });
    out
}

/// What `--json` prints for the whole run.
fn report_json(report: &mut Report, single: bool, dry_run: bool) -> serde_json::Value {
    if dry_run {
        return serde_json::json!({
            "dry_run": true,
            "would_prune": report.pruned,
            "refused": report.refused,
            "freed_bytes": report.freed,
            "shared_bytes": report.shared,
            "grafts": report.grafts,
        });
    }
    if single {
        return report.grafts.pop().unwrap_or_default();
    }
    serde_json::json!({
        "pruned": report.pruned,
        "refused": report.refused,
        "grafts": report.grafts,
    })
}

/// Adds a dry run's decision to the totals.
fn count(report: &mut Report, decision: &Decision) {
    if decision.refuses() {
        report.refused += 1;
        return;
    }
    report.pruned += 1;
    if let Some(usage) = decision.usage {
        report.freed = report.freed.saturating_add(usage.freed);
        report.shared = report.shared.saturating_add(usage.shared);
    }
}

/// One graft's dry-run line, with what a real prune would do about it.
fn dry_line(record: &GraftRecord, decision: &Decision, out: &mut Output) {
    let name = &record.name;
    let verb = if decision.refuses() {
        "would refuse"
    } else {
        "would prune"
    };
    let space = match decision.usage {
        Some(usage) => format!(
            "frees {}, {} shared with Root and the layer cache",
            human_bytes(usage.freed),
            human_bytes(usage.shared)
        ),
        None => decision
            .space_note
            .clone()
            .unwrap_or_else(|| "space unknown".to_owned()),
    };
    let _ = writeln!(out.stdout, "{verb:<12}  {:<24} {space}", name.as_str());
    if let Some(refusal) = &decision.refusal {
        for line in crate::agent::text(refusal).lines() {
            let _ = writeln!(out.stdout, "    {line}");
        }
    }
    if let Some(branch) = &decision.saved
        && !decision.refuses()
    {
        let _ = writeln!(
            out.stdout,
            "    its work is already on branch {branch}, so pruning keeps it"
        );
    }
    if let Some(dir) = &record.workdir
        && !decision.refuses()
    {
        let _ = writeln!(
            out.stdout,
            "    it would be forgotten, not deleted: its files stay in {} (adopted)",
            dir.display()
        );
    }
}

/// The totals a dry run ends with, and the promise it keeps.
fn dry_summary(report: &Report, out: &mut Output) {
    let total = report.pruned + report.refused;
    let grafts = if total == 1 { "graft" } else { "grafts" };
    let mut line = if report.pruned == 0 {
        format!("Would prune nothing: all {total} {grafts} would be refused.")
    } else if total == 1 {
        format!(
            "Would prune the graft, freeing {}, with {} of what it holds shared with Root and \
             the layer cache.",
            human_bytes(report.freed),
            human_bytes(report.shared),
        )
    } else {
        format!(
            "Would prune {} of {total} {grafts}, freeing {}, with {} of what those trees hold \
             shared with Root and the layer cache.",
            report.pruned,
            human_bytes(report.freed),
            human_bytes(report.shared),
        )
    };
    if report.refused > 0 && report.pruned > 0 {
        let _ = write!(line, " {} would be refused.", report.refused);
    }
    line.push('\n');
    line.push_str("Nothing was moved, deleted or recorded (dry run).\n");
    out.stdout.push_str(&line);
}

/// One graft's dry-run `--json` object: the decision, the work it would
/// discard, the processes inside it and the space it would free.
fn dry_object(record: &GraftRecord, decision: &Decision) -> serde_json::Value {
    let mut v = serde_json::json!({
        "name": record.name.as_str(),
        "state": record.state.as_str(),
        "decision": if decision.refuses() { "refuse" } else { "prune" },
    });
    if let Some(code) = decision.code {
        v["code"] = serde_json::json!(code);
    }
    if let Some(refusal) = &decision.refusal {
        v["reason"] = serde_json::json!(crate::agent::text(refusal));
    }
    if let Some(usage) = decision.usage {
        v["on_disk_bytes"] = serde_json::json!(usage.on_disk);
        v["freed_bytes"] = serde_json::json!(usage.freed);
        v["shared_bytes"] = serde_json::json!(usage.shared);
    }
    if let Some(note) = &decision.space_note {
        v["space_note"] = serde_json::json!(note);
    }
    if !decision.risk.files.is_empty() {
        v["discarded_files"] = serde_json::json!(
            decision
                .risk
                .files
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
        );
    }
    if !decision.risk.commits.is_empty() {
        v["discarded_commits"] = serde_json::json!(decision.risk.commits);
    }
    if !decision.holders.is_empty() {
        v["processes"] = serde_json::json!(
            decision
                .holders
                .iter()
                .map(|h| serde_json::json!({
                    "pid": h.pid,
                    "command": h.command,
                    "path": h.path.display().to_string(),
                    "held": h.held.describe(),
                }))
                .collect::<Vec<_>>()
        );
    }
    v["saved_on"] = serde_json::json!(decision.saved);
    v["left_in_place"] =
        serde_json::json!(record.workdir.as_ref().map(|d| d.display().to_string()));
    v
}

/// Removes one graft, once [`decide`] has said it may go.
fn prune_one(
    ctx: &mut Ctx,
    record: &GraftRecord,
    decision: &Decision,
    wait: bool,
    out: &mut Output,
) -> anyhow::Result<()> {
    if record.backend.is_virtual() {
        return prune_virtual(ctx, record, decision.saved.as_deref(), out);
    }
    let name = &record.name;
    let path = ctx.dir(record);
    if record.state != GraftState::Pruned {
        ctx.located.store.set_state(record.id, GraftState::Pruned)?;
    }
    crate::blueprints::release(ctx, record, out)?;
    // An adopted graft is not graft's to remove: its directory stays where
    // the agent put it, and graft only forgets the record (ADR 0051).
    let adopted = record.workdir.clone();
    if adopted.is_none() {
        // The registration names the working tree's path, so it goes first,
        // while the tree is still where it names (ADR 0036).
        let checked =
            matches!(record.state, GraftState::Pruned | GraftState::Integrated) || path.is_dir();
        unregister(ctx, name, checked, out)?;
        // Deleting a large build tree takes seconds: move it aside, then
        // delete it after returning.
        let retired = ctx.backend.retire(name, record.id)?;
        if retired && (wait || !spawn_trash_sweeper(ctx)) {
            sweep_trash(ctx, true)?;
        }
    }
    remove_tmp(ctx, record.id)?;
    ctx.located.repo.unpin(record.id)?;
    ctx.located.store.delete_graft(record.id)?;
    out.stdout.push_str(&pruned_line(
        name,
        decision.saved.as_deref(),
        adopted.as_deref(),
    ));
    Ok(())
}

/// What prune prints: the graft, the branch its work is safe on, and the
/// directory an adopted graft was left in.
fn pruned_line(name: &GraftName, saved: Option<&str>, adopted: Option<&Path>) -> String {
    let mut line = match saved {
        Some(b) => format!("Pruned graft {name}; its files are on branch {b}\n"),
        None => format!("Pruned graft {name}\n"),
    };
    if let Some(dir) = adopted {
        let _ = writeln!(
            line,
            "  left {} untouched: it was adopted, so its files are yours",
            dir.display()
        );
    }
    line
}

/// Starts `graft __empty-trash` for this Root, detached, with no stdio
/// (so `graft mcp` does not wait for it). `false` if it could not start.
fn spawn_trash_sweeper(ctx: &Ctx) -> bool {
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("__empty-trash")
        .current_dir(&ctx.located.record.path)
        .env("GRAFT_HOME", ctx.home.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(id) = graft_daemon::client::request_id() {
        cmd.env(graft_core::REQUEST_ID_ENV, id);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    match cmd.spawn() {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "starting the background delete");
            false
        }
    }
}

/// `graft __empty-trash`: deletes the working trees prune moved aside,
/// unless another sweeper already is.
pub(crate) fn empty_trash(env: &Environment) -> anyhow::Result<Output> {
    sweep_trash(&open(env)?, false)?;
    Ok(Output::default())
}

/// Empties the trash under `trash.lock`, waiting for it if `wait`, else
/// leaving it to the sweeper that holds it. How many trees went.
pub(crate) fn sweep_trash(ctx: &Ctx, wait: bool) -> anyhow::Result<usize> {
    let path = ctx.root_dir().join("trash.lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    if wait {
        lock.lock()
            .with_context(|| format!("locking {}", path.display()))?;
    } else if lock.try_lock().is_err() {
        return Ok(0);
    }
    Ok(ctx.backend.empty_trash()?)
}

/// Removes the graft's `graft run` temp dir, `$GRAFT_HOME/roots/<root-id>/tmp/<graft-id>/`.
fn remove_tmp(ctx: &Ctx, id: graft_core::GraftId) -> anyhow::Result<()> {
    let dir = crate::run::tmp_dir(&ctx.root_dir(), id);
    match std::fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("inspecting {}", dir.display())),
        Ok(m) if !m.is_dir() => bail!("{} is not a directory; not removing it", dir.display()),
        Ok(_) => {}
    }
    std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))
}

/// The commit a graft's working tree is compared against when deciding
/// whether pruning would lose work: its base, or for a landed graft the
/// commit it landed, since what landed is in Root already (ADR 0060).
fn since_base(ctx: &Ctx, record: &GraftRecord) -> anyhow::Result<graft_core::CommitId> {
    if record.state == GraftState::Integrated {
        if let Some(request) = ctx.located.store.last_landed(record.id)?
            && let Some(commit) = request.commit
        {
            return commit
                .parse()
                .with_context(|| format!("reading the commit graft {} landed", record.name));
        }
        // `graft queue --prune` can drop the landed request. The tree's own
        // HEAD is then the closest thing to what landed: integrate leaves it
        // where it was.
        if let Ok(head) = crate::integrate::git(&ctx.dir(record), &["rev-parse", "HEAD"])
            && let Ok(head) = head.trim().parse()
        {
            return Ok(head);
        }
    }
    Ok(record.base_commit.clone())
}

/// Removes a virtual graft: graftd unmounts it (lazily if busy) and drops its
/// delta, then the mount point, pin and record go. [`decide`] has already
/// refused it if its delta is the only copy of what it holds.
fn prune_virtual(
    ctx: &mut Ctx,
    record: &GraftRecord,
    saved: Option<&str>,
    out: &mut Output,
) -> anyhow::Result<()> {
    let name = &record.name;
    let mut client = daemon(&ctx.home, out)?;
    if record.state != GraftState::Pruned {
        ctx.located.store.set_state(record.id, GraftState::Pruned)?;
    }
    crate::blueprints::release(ctx, record, out)?;
    // graftd unmounts and removes the mount point, staging files, .git,
    // delta and blobs nothing else uses.
    let pruned = client.prune(&ctx.located.record.id, name)?;
    if pruned.lazy {
        out.warnings.push(format!(
            "graft {name} was in use, so it was {}",
            if cfg!(target_os = "macos") {
                "unmounted forcibly: processes with open files in it get errors"
            } else {
                "unmounted lazily: processes with open files keep them until they close them"
            }
        ));
    }
    ReflinkBackend::new(ctx.backend.mounts().join(".layer-build")).prune(name, record.id)?;
    // A registered virtual graft is locked, so its registration is always
    // there for the lost-work check. Ref grafts are never registered.
    if !record.is_ref() {
        unregister(ctx, name, true, out)?;
    }
    remove_tmp(ctx, record.id)?;
    ctx.located.repo.unpin(record.id)?;
    ctx.located.store.delete_graft(record.id)?;
    out.stdout.push_str(&pruned_line(name, saved, None));
    Ok(())
}
/// Arguments for `graft log`.
#[derive(Debug, clap::Args)]
pub(crate) struct LogArgs {
    /// The graft's name.
    name: String,
    /// Print JSON: `{graft, entries: [{seq, at, kind, path, ...}],
    /// note}`.
    #[arg(long)]
    json: bool,
}

/// Prints a graft's op log, oldest first.
pub(crate) fn log(args: &LogArgs, env: &Environment) -> anyhow::Result<Output> {
    use graft_store::delta::Op;
    let name = parse_name(&args.name)?;
    let ctx = open(env)?;
    let record = find(&ctx.located.store, &name)?;
    let mut warnings = Vec::new();
    if record.backend.is_virtual() {
        crate::virtual_grafts::sync(&ctx.home, &ctx.located, &record, &mut warnings);
    }
    let records = ctx.located.store.op_log(record.id)?;
    if records.is_empty() {
        let note = if record.backend.is_virtual() {
            "nothing written yet"
        } else {
            "only virtual (fuse or nfs) grafts keep an op log"
        };
        let mut out = Output::stdout(format!("graft {name}: {note}\n"));
        if args.json {
            out.json = Some(serde_json::json!({
                "graft": name.as_str(),
                "entries": [],
                "note": note,
            }));
        }
        return Ok(out);
    }
    let show = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
    let mut out = String::new();
    let mut entries = Vec::new();
    for r in records {
        let mut entry = serde_json::Map::new();
        entry.insert("seq".to_owned(), serde_json::json!(r.seq));
        entry.insert("at".to_owned(), serde_json::json!(r.at.to_string()));
        entry.insert("kind".to_owned(), serde_json::json!(r.op.kind()));
        if let Some(actor) = &r.actor {
            entry.insert("actor".to_owned(), serde_json::json!(actor));
        }
        let detail = match &r.op {
            Op::Write {
                path, blob, mode, ..
            } => {
                entry.insert("path".to_owned(), serde_json::json!(show(path)));
                entry.insert("blob".to_owned(), serde_json::json!(blob.to_string()));
                entry.insert("mode".to_owned(), serde_json::json!(mode));
                format!("{} ({}, {mode:o})", show(path), &blob.to_string()[..12])
            }
            Op::Rename { from, to } => {
                entry.insert("from".to_owned(), serde_json::json!(show(from)));
                entry.insert("to".to_owned(), serde_json::json!(show(to)));
                format!("{} -> {}", show(from), show(to))
            }
            Op::Symlink { path, target } => {
                entry.insert("path".to_owned(), serde_json::json!(show(path)));
                entry.insert("target".to_owned(), serde_json::json!(show(target)));
                format!("{} -> {}", show(path), show(target))
            }
            Op::Mkdir { path, mode } | Op::Chmod { path, mode } => {
                entry.insert("path".to_owned(), serde_json::json!(show(path)));
                entry.insert("mode".to_owned(), serde_json::json!(mode));
                format!("{} ({mode:o})", show(path))
            }
            Op::Touch { path, mtime } => {
                entry.insert("path".to_owned(), serde_json::json!(show(path)));
                entry.insert("mtime".to_owned(), serde_json::json!(mtime));
                format!("{} (mtime {mtime})", show(path))
            }
            Op::Unlink { path } | Op::Rmdir { path } => {
                entry.insert("path".to_owned(), serde_json::json!(show(path)));
                show(path)
            }
            Op::Rewind { to } => {
                entry.insert("to".to_owned(), serde_json::json!(to));
                format!("to op {to}")
            }
            Op::Rebase { base } => {
                entry.insert("base".to_owned(), serde_json::json!(base));
                format!("onto {}", &base[..base.len().min(12)])
            }
        };
        entries.push(serde_json::Value::Object(entry));
        let _ = write!(out, "{:>6}  {}  {:<8}  {detail}", r.seq, r.at, r.op.kind());
        if let Some(actor) = &r.actor {
            let _ = write!(out, "  [{actor}]");
        }
        out.push('\n');
    }
    let mut output = Output {
        stdout: out,
        warnings,
        ..Output::default()
    };
    if args.json {
        output.json = Some(serde_json::json!({
            "graft": name.as_str(),
            "entries": entries,
            "note": serde_json::Value::Null,
        }));
    }
    Ok(output)
}
