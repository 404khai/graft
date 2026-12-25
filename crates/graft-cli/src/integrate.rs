//! `graft integrate`, `graft queue` and `graft rebase` (ADR 0017).
//!
//! Integration happens in a scratch reflink checkout of the target's head
//! under `$GRAFT_HOME/roots/<root-id>/integrate/`: the graft's changes are
//! merged in file by file, conflicts go to the resolver hook, the test gate
//! runs confined, and only then is a commit made and one ref of Root moved
//! with compare-and-swap. Root's working tree is never written, unless the
//! operator passes `--update-checkout` for the branch Root has checked out.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, bail};
use graft_blueprint::{
    BLUEPRINT_FILE, IntegrateMode, IntegrateSpec, SidecarPolicy, parse_integrate,
};
use graft_core::{CommitId, GraftId, GraftName, GraftState};
use graft_fs::{FsBackend, GraftSpec, ReflinkBackend};
use graft_integrate::{DeletedIn, Merged, Merger, Method};
use graft_root::Repo;
use graft_root::graft::{Change, ChangeKind, ChangeTimes, FileDiff, GraftRepo};
use graft_store::{GraftRecord, Integration, IntegrationState};

use crate::grafts::{Ctx, find, open, parse_name};
use crate::timing::time;
use crate::{Environment, Output};

/// Arguments for `graft integrate`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent command-line flags
pub(crate) struct IntegrateArgs {
    /// The grafts to integrate, in order.
    #[arg(required = true)]
    names: Vec<String>,
    /// The branch to land on. Defaults to `[integrate] branch` in
    /// graft.toml, then the branch Root has checked out.
    #[arg(long, value_name = "BRANCH")]
    onto: Option<String>,
    /// Create the target branch at Root's HEAD if it does not exist.
    #[arg(long)]
    create_branch: bool,
    /// A test gate for this call, run like `[integrate] test` (which it
    /// replaces). Given on the command line, it needs no `graft trust`.
    #[arg(long, value_name = "COMMAND")]
    test: Option<String>,
    /// Message for squash or the final uncommitted-changes commit.
    #[arg(long, short)]
    message: Option<String>,
    /// Squash the graft into one commit instead of preserving its history.
    #[arg(long)]
    squash: bool,
    /// Run every step except landing.
    #[arg(long)]
    dry_run: bool,
    /// Prune each graft once it has landed, instead of marking it
    /// integrated.
    #[arg(long)]
    prune: bool,
    /// Allow landing on the branch Root has checked out: it is
    /// fast-forwarded with `git merge --ff-only`, which needs a clean
    /// working tree unless `--allow-dirty` says otherwise.
    #[arg(long)]
    update_checkout: bool,
    /// With `--update-checkout`, fast-forward Root even when its working
    /// tree has uncommitted changes, as long as none of those paths is one
    /// the integration lands. Changes to files being landed still stop it,
    /// named, with no work lost either way.
    #[arg(long, requires = "update_checkout")]
    allow_dirty: bool,
    /// A task description for the resolver hook.
    #[arg(long, value_name = "FILE")]
    task: Option<PathBuf>,
    /// Commit in Root and stop there: `graft land --no-push` for the branch
    /// Root has checked out.
    #[arg(long)]
    commit: bool,
    /// Commit in Root and push it to the branch's upstream: the same as
    /// `graft land`.
    #[arg(long)]
    push: bool,
    /// Print JSON: `{"results": [{graft, target, state, code, commit, commits, commit_count,
    /// landing, checkout, output}], "gated": bool, "radar": [overlaps involving them]}`,
    /// where `landing` is `{paths, added, modified, deleted, changes: [{path, status}]}`.
    #[arg(long)]
    json: bool,
}

impl IntegrateArgs {
    /// The call `graft land` makes (ADR 0058): onto the branch Root has
    /// checked out, fast-forwarding it, asking for JSON back.
    pub(crate) fn landing(names: Vec<String>, target: &str, args: &crate::land::LandArgs) -> Self {
        Self {
            names,
            onto: Some(target.to_owned()),
            create_branch: false,
            test: None,
            message: args.message(),
            squash: args.squash(),
            dry_run: args.dry_run(),
            prune: args.prune(),
            update_checkout: true,
            allow_dirty: args.allow_dirty(),
            task: None,
            commit: false,
            push: false,
            json: true,
        }
    }

    /// Whether this call asks for `graft land` instead: `--commit` lands
    /// without pushing, `--push` lands and pushes.
    pub(crate) fn lands(&self) -> bool {
        self.commit || self.push
    }

    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    pub(crate) fn onto(&self) -> Option<&str> {
        self.onto.as_deref()
    }

    pub(crate) fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub(crate) fn squash(&self) -> bool {
        self.squash
    }

    pub(crate) fn push(&self) -> bool {
        self.push
    }

    pub(crate) fn prune(&self) -> bool {
        self.prune
    }

    pub(crate) fn allow_dirty(&self) -> bool {
        self.allow_dirty
    }

    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    pub(crate) fn json(&self) -> bool {
        self.json
    }
}

/// Arguments for `graft queue`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent command-line flags
pub(crate) struct QueueArgs {
    /// How many recent requests to show.
    #[arg(long, default_value_t = 20)]
    limit: u32,
    /// Show every request's full output (stopped ones show three lines
    /// by default).
    #[arg(long, short)]
    verbose: bool,
    /// List the requests that can never run again, then remove them: those
    /// whose graft is gone or is no longer live. Landed requests stay.
    #[arg(long)]
    prune: bool,
    /// With `--prune`, remove every request, landed ones included.
    #[arg(long, requires = "prune")]
    all: bool,
    /// With `--prune`, list what would be removed and remove nothing.
    #[arg(long, requires = "prune")]
    dry_run: bool,
    /// Print JSON: `{requests: [{id, state, graft, target, commit,
    /// dry_run, message, output, enqueued_at, updated_at}], total,
    /// limit}`, or with `--prune` `{prune, dry_run, removed: [{id,
    /// state, graft, target, reason}], removed_count, remaining}`.
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft reopen`.
#[derive(Debug, clap::Args)]
pub(crate) struct ReopenArgs {
    /// The graft to reopen.
    name: String,
    /// The branch to reopen onto. Defaults to the branch it landed on.
    #[arg(long, value_name = "BRANCH")]
    onto: Option<String>,
    /// Print JSON: `{name, target, base, landed, merged, moved, changed}`.
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft rebase`.
#[derive(Debug, clap::Args)]
pub(crate) struct RebaseArgs {
    /// The graft to move.
    name: String,
    /// The branch whose head to move it to (default as for integrate).
    #[arg(long, value_name = "BRANCH")]
    onto: Option<String>,
    /// Print JSON: `{graft, target, base, already_based, rebased,
    /// notes: [...]}`.
    #[arg(long)]
    json: bool,
}

/// Runs `git` in `dir` and returns its stdout, trimmed.
pub(crate) fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .context("running git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The `[integrate]` table at `commit`.
fn spec_at(repo: &Repo, commit: &CommitId) -> anyhow::Result<IntegrateSpec> {
    let text = repo
        .read_file_at(commit, Path::new(BLUEPRINT_FILE))?
        .map(String::from_utf8)
        .transpose()
        .context("graft.toml is not valid UTF-8")?
        .unwrap_or_default();
    Ok(parse_integrate(&text, BLUEPRINT_FILE)?)
}

/// The trust hashes of the integrate gate and resolver.
pub(crate) fn approvals(spec: &IntegrateSpec) -> Vec<(graft_core::CommandHash, String)> {
    let shell = spec
        .shell
        .as_ref()
        .map_or_else(String::new, |s| format!(" under `{s}`"));
    let mut out = Vec::new();
    if let Some(t) = &spec.test {
        out.push(format!("test `{t}`{shell}"));
    }
    if let Some(r) = &spec.resolver {
        out.push(format!("resolver `{r}`{shell}"));
    }
    out.into_iter()
        .map(|item| {
            (
                graft_root::layer::blueprint_item_hash("integrate", &item),
                format!("integrate {item}"),
            )
        })
        .collect()
}

/// `graft trust`'s approvals for `[integrate]` at `commit`.
pub(crate) fn approvals_at(
    repo: &Repo,
    commit: &CommitId,
) -> anyhow::Result<Vec<(graft_core::CommandHash, String)>> {
    Ok(approvals(&spec_at(repo, commit)?))
}

/// The branch to land on: `--onto`, `[integrate] branch`, Root's branch.
pub(crate) fn target_branch(ctx: &Ctx, onto: Option<&str>) -> anyhow::Result<String> {
    Ok(target(ctx, onto)?.branch)
}

/// The branch a landing goes to, and what chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    /// The branch.
    pub(crate) branch: String,
    /// Where it came from.
    pub(crate) source: TargetSource,
}

/// What chose the target branch, so a landing can say why it picked one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetSource {
    /// `--onto` on the command line.
    Onto,
    /// `[integrate] branch` in graft.toml at Root's HEAD.
    Blueprint,
    /// The branch Root has checked out.
    RootHead,
}

impl TargetSource {
    /// The value in `--json`: one of `onto`, `integrate_branch`,
    /// `root_head`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Onto => "onto",
            Self::Blueprint => "integrate_branch",
            Self::RootHead => "root_head",
        }
    }

    /// How a text report names it.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Onto => "--onto",
            Self::Blueprint => "[integrate] branch in graft.toml",
            Self::RootHead => "the branch Root has checked out",
        }
    }
}

/// The target branch and what chose it: `--onto`, then `[integrate] branch`
/// in graft.toml, then Root's checked-out branch.
pub(crate) fn target(ctx: &Ctx, onto: Option<&str>) -> anyhow::Result<Target> {
    if let Some(b) = onto {
        return Ok(Target {
            branch: b.trim_start_matches("refs/heads/").to_owned(),
            source: TargetSource::Onto,
        });
    }
    let head = ctx.located.repo.head_commit()?;
    if let Some(b) = spec_at(&ctx.located.repo, &head)?.branch {
        return Ok(Target {
            branch: b,
            source: TargetSource::Blueprint,
        });
    }
    match ctx.located.repo.head_ref()? {
        Some(r) => Ok(Target {
            branch: r.trim_start_matches("refs/heads/").to_owned(),
            source: TargetSource::RootHead,
        }),
        None => bail!("Root's HEAD is detached; choose a branch with --onto"),
    }
}

/// The commit `branch` points at in Root.
pub(crate) fn branch_head(ctx: &Ctx, branch: &str) -> anyhow::Result<CommitId> {
    ctx.located
        .repo
        .resolve_commit(&format!("refs/heads/{branch}"))
        .with_context(|| format!("no branch {branch} in Root"))
}

/// Where a request starts.
struct Start {
    /// The target's head, or Root's HEAD for a branch to create.
    head: CommitId,
    /// The target does not exist yet; landing creates it.
    new_branch: bool,
}

/// The [`Start`] on `branch`; a missing one is an error unless `create`.
fn start_of(ctx: &Ctx, branch: &str, create: bool) -> anyhow::Result<Start> {
    match branch_head(ctx, branch) {
        Ok(head) => Ok(Start {
            head,
            new_branch: false,
        }),
        Err(_) if create => Ok(Start {
            head: ctx.located.repo.head_commit()?,
            new_branch: true,
        }),
        Err(e) => Err(e.context("pass --create-branch to create it")),
    }
}

/// A graft's changes against its base, with contents.
///
/// What this returns is committed, so a virtual graft's mount is settled
/// first: a write the NFS client has not flushed yet is in the mount and not
/// in the delta, and landing without it would write an incomplete change set
/// (ADR 0068).
pub(crate) fn changes(
    ctx: &Ctx,
    record: &GraftRecord,
    out: &mut Output,
) -> anyhow::Result<Vec<FileDiff>> {
    let path = ctx.dir(record);
    if record.backend.is_virtual() {
        return crate::virtual_grafts::diffs_settled(
            &ctx.home,
            &ctx.located,
            &ctx.root_dir(),
            &path,
            record,
            &mut out.warnings,
        );
    }
    Ok(GraftRepo::open(&path)?.diff_since(&record.base_commit)?)
}

/// The permission bits of `path` in the graft, if it is a file there.
pub(crate) fn graft_mode(ctx: &Ctx, record: &GraftRecord, path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::symlink_metadata(ctx.dir(record).join(path))
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|m| m.permissions().mode() & 0o777)
}

/// What merging a graft's changes into a directory did.
#[derive(Default)]
struct Applied {
    structural: Vec<PathBuf>,
    conflicts: Vec<(PathBuf, String)>,
    /// Files one side deleted and the other changed; the change was kept.
    kept: Vec<(PathBuf, DeletedIn)>,
    /// A conflict was left with no Mergiraf to try it on.
    mergiraf_untried: bool,
}

/// What the target held for one incoming path before the landing: the
/// graft's base version and the target's.
struct Baseline {
    path: PathBuf,
    base: Option<Vec<u8>>,
    ours: Option<Vec<u8>>,
}

/// The target's version of each path `diffs` changes, read from `dir` while
/// it still holds exactly the target's head.
fn baselines(dir: &Path, diffs: &[FileDiff]) -> anyhow::Result<Vec<Baseline>> {
    diffs
        .iter()
        .map(|d| {
            let ours = read_entry(&dir.join(&d.change.path))?.map(|(b, _)| b);
            Ok(Baseline {
                path: d.change.path.clone(),
                base: d.old.clone(),
                ours,
            })
        })
        .collect()
}

/// The paths in `before` whose landing drops changes the target made since
/// the graft's base: a graft behind the shared files it touches.
fn lost_paths(before: &[Baseline], dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut lost: Vec<PathBuf> = Vec::new();
    for b in before {
        let landed = read_entry(&dir.join(&b.path))?.map(|(c, _)| c);
        if graft_integrate::lost_target_changes(
            b.base.as_deref(),
            b.ours.as_deref(),
            landed.as_deref(),
        ) && !lost.contains(&b.path)
        {
            lost.push(b.path.clone());
        }
    }
    Ok(lost)
}

/// Logs the merges worth knowing about: structural ones, and the
/// delete/modify resolutions (ADR 0054).
fn log_applied(applied: &Applied, log: &mut String) {
    if !applied.structural.is_empty() {
        let paths: Vec<_> = applied
            .structural
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let _ = writeln!(log, "structural merge (Mergiraf): {}", paths.join(", "));
    }
    if applied.kept.is_empty() {
        return;
    }
    for (path, side) in &applied.kept {
        let _ = writeln!(
            log,
            "kept {}: {}; {}",
            path.display(),
            side.describe(),
            match side {
                DeletedIn::Graft => "the graft's deletion did not land",
                DeletedIn::Root => "the file lands again",
            }
        );
    }
    log.push_str(KEPT_HINT);
}

/// What to do about a deletion that lost to a change.
const KEPT_HINT: &str = "note: a change wins over a deletion; to remove a file another thread changed, delete it in a graft based on the newer target\n";

/// Drops the files the landing's deletions leave behind in `dir`
/// (ADR 0054): `game/foo.gd` gone, `game/foo.gd.uid` still there. Under
/// `sidecars = "report"` it lists them instead.
fn drop_sidecars(
    dir: &Path,
    spec: &IntegrateSpec,
    diffs: &[FileDiff],
    log: &mut String,
) -> anyhow::Result<()> {
    let mut changed = std::collections::BTreeSet::new();
    let mut deleted = std::collections::BTreeSet::new();
    for d in diffs {
        changed.insert(d.change.path.clone());
        if std::fs::symlink_metadata(dir.join(&d.change.path)).is_err() {
            deleted.insert(d.change.path.clone());
        }
    }
    for (sidecar, file) in crate::sidecars::left_behind(dir, &deleted, &changed, |_| true) {
        if spec.sidecars == SidecarPolicy::Report {
            let _ = writeln!(
                log,
                "sidecar left behind by {}: {} ([integrate] sidecars = \"report\")",
                file.display(),
                sidecar.display()
            );
            continue;
        }
        match std::fs::remove_file(dir.join(&sidecar)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(e).with_context(|| format!("removing {}", sidecar.display()));
            }
        }
        let _ = writeln!(
            log,
            "sidecar dropped with {}: {}",
            file.display(),
            sidecar.display()
        );
    }
    Ok(())
}

/// The log lines a landing always shows, even when it succeeds: the
/// delete/modify resolutions and the sidecars it dropped.
fn notes_of(log: &str) -> Vec<String> {
    log.lines()
        .filter(|line| {
            line.starts_with("kept ") || line.starts_with("sidecar ") || line.starts_with("note: ")
        })
        .map(str::to_owned)
        .collect()
}

/// What to tell people when Mergiraf, which nothing tried, may have merged
/// the conflicts structurally: only ever said when it is not installed.
const NO_MERGIRAF_NOTE: &str = "note: Mergiraf is not installed (set GRAFT_MERGIRAF \
or put it on PATH); where it supports the language, it merges some conflicts structurally";

/// The warning for a landing that drops newer changes on the target,
/// naming the graft and the files.
fn stale_warning(lost: &[PathBuf], graft: &str, target: &str, base: &CommitId) -> Option<String> {
    const SHOWN: usize = 5;
    if lost.is_empty() {
        return None;
    }
    let mut paths = lost
        .iter()
        .take(SHOWN)
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    if lost.len() > SHOWN {
        let _ = write!(paths, " and {} more", lost.len() - SHOWN);
    }
    Some(format!(
        "your branch is behind shared files you touch: landing graft {graft} drops changes \
{target} made since its base {} to {paths}; rebase onto {target}, or check the merge kept them",
        base.short(7)
    ))
}

/// Merges `diffs` into `dir`, whose files are "ours". Conflicting files
/// get conflict markers where both sides have them.
fn apply(dir: &Path, diffs: &[FileDiff], merger: &Merger) -> anyhow::Result<Applied> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut applied = Applied::default();
    for d in diffs {
        let target = dir.join(&d.change.path);
        let (ours, ours_link) = read_entry(&target)?.map_or((None, false), |(b, l)| (Some(b), l));
        let theirs_link = d.mode == 0o120_000;
        if ours_link || theirs_link {
            // Symlinks are not merged: one side must have left it alone.
            if ours.as_deref() == d.new.as_deref() && ours_link == theirs_link {
                continue;
            }
            if ours.as_deref() == d.old.as_deref() && ours_link == (d.old_mode == Some(0o120_000)) {
                write_entry(&target, d.new.as_deref(), theirs_link)?;
                continue;
            }
            applied.conflicts.push((
                d.change.path.clone(),
                "a symlink changed in both Root and the graft".to_owned(),
            ));
            continue;
        }
        let result = merger.merge(
            &d.change.path,
            d.old.as_deref(),
            ours.as_deref(),
            d.new.as_deref(),
            dir,
        )?;
        let contents = match result {
            Merged::Clean { contents, method } => {
                if method == Method::Structural {
                    applied.structural.push(d.change.path.clone());
                }
                contents
            }
            Merged::Kept { contents, side } => {
                applied.kept.push((d.change.path.clone(), side));
                Some(contents)
            }
            Merged::Conflict { markers, reason } => {
                applied.conflicts.push((d.change.path.clone(), reason));
                applied.mergiraf_untried |= merger.mergiraf().is_none();
                match markers {
                    Some(m) => Some(m),
                    None => continue,
                }
            }
        };
        match contents {
            Some(bytes) => {
                if let Some(p) = target.parent() {
                    std::fs::create_dir_all(p)
                        .with_context(|| format!("creating {}", p.display()))?;
                }
                std::fs::write(&target, bytes)
                    .with_context(|| format!("writing {}", target.display()))?;
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(d.mode & 0o777))?;
            }
            None => match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("removing {}", target.display())),
            },
        }
    }
    Ok(applied)
}

/// The contents of `path` (a symlink's target), and whether it is a
/// symlink; `None` if absent.
pub(crate) fn read_entry(path: &Path) -> anyhow::Result<Option<(Vec<u8>, bool)>> {
    use std::os::unix::ffi::OsStrExt as _;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("inspecting {}", path.display())),
    };
    if meta.file_type().is_symlink() {
        let t = std::fs::read_link(path).with_context(|| format!("reading {}", path.display()))?;
        return Ok(Some((t.as_os_str().as_bytes().to_vec(), true)));
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Some((bytes, false)))
}

/// Replaces `path` with a file or a symlink (`contents` is its target), or
/// removes it if `contents` is `None`.
pub(crate) fn write_entry(path: &Path, contents: Option<&[u8]>, link: bool) -> anyhow::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => bail!("{} is a directory", path.display()),
        Ok(_) => {
            std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))?;
        }
        Err(_) => {}
    }
    let Some(bytes) = contents else {
        return Ok(());
    };
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).with_context(|| format!("creating {}", p.display()))?;
    }
    if link {
        std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(bytes), path)
            .with_context(|| format!("creating symlink {}", path.display()))
    } else {
        std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))
    }
}

/// Whether `path` is a symlink in the graft.
pub(crate) fn graft_is_link(ctx: &Ctx, record: &GraftRecord, path: &Path) -> bool {
    std::fs::symlink_metadata(ctx.dir(record).join(path)).is_ok_and(|m| m.file_type().is_symlink())
}

/// Admits every change of `record` against other live grafts' claims
/// (ADR 0018); the refusals, if any. Reflink grafts never pass writes
/// through Graft, so this is where their claims are enforced.
fn claims_refuse(
    ctx: &mut Ctx,
    record: &GraftRecord,
    diffs: &[FileDiff],
) -> anyhow::Result<Option<String>> {
    let claims = crate::plan::claims_for_admission(&ctx.located.store, None)?;
    if claims.iter().all(|c| c.graft == record.name.as_str()) {
        return Ok(None);
    }
    let mine = crate::plan::plan_of(&claims, record.name.as_str());
    let mut refused = String::new();
    for d in diffs {
        let changed = graft_radar::symbols::changed_symbols(
            &d.change.path,
            d.old.as_deref(),
            d.new.as_deref(),
        );
        let verdict = graft_sched::admission::admit(
            record.name.as_str(),
            mine.as_ref(),
            &d.change.path,
            changed.as_ref(),
            &claims,
        );
        if verdict != graft_sched::admission::Verdict::Allowed {
            let text = verdict.describe();
            let path = d.change.path.display().to_string();
            ctx.located
                .store
                .record_admission(record.name.as_str(), &path, &text)?;
            let _ = writeln!(refused, "{path}: {text}");
        }
    }
    Ok((!refused.is_empty()).then_some(refused))
}

/// Whether `bytes` still has a conflict marker line.
fn has_markers(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .lines()
        .any(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> ") || l == "=======")
}

/// The commit message for graft `record`.
fn message_for(
    ctx: &Ctx,
    record: &GraftRecord,
    given: Option<&str>,
    originals: &[String],
) -> String {
    // The subjects come from the commits' own objects: the same text
    // `git log --format=%s (%h)` prints, without starting a process.
    let listed = || -> Option<String> {
        let repo = graft_root::Repo::discover(&ctx.dir(record)).ok()?;
        let mut lines = Vec::with_capacity(originals.len());
        for original in originals {
            let id: CommitId = original.parse().ok()?;
            let subject = repo.subject(&id).ok()??;
            lines.push(format!("{subject} ({})", id.short(7)));
        }
        Some(format!(
            "chore: integrate graft {}\n\n{}",
            record.name,
            lines.join("\n")
        ))
    };
    let subject = given
        .map(str::to_owned)
        .or_else(|| if originals.is_empty() { None } else { listed() });
    let subject = subject.unwrap_or_else(|| format!("chore: integrate graft {}", record.name));
    format!("{subject}\n\nGraft: {} {}\n", record.name, record.id)
}

/// Commits made in the graft since its base, in dependency order.
fn original_commits(ctx: &Ctx, record: &GraftRecord) -> anyhow::Result<Vec<String>> {
    let source = ctx.dir(record);
    if record.backend.is_virtual()
        && !crate::virtual_grafts::has_git(&ctx.located, &ctx.root_dir(), &source, record)
    {
        return Ok(Vec::new());
    }
    let range = format!("{}..HEAD", record.base_commit);
    Ok(
        git(&source, &["rev-list", "--reverse", "--topo-order", &range])?
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

/// What a landing stages and commits once its tree is final.
struct Pending<'a> {
    /// The graft's own change, as the replay left it.
    diffs: &'a [FileDiff],
    /// The graft's commits, for the message.
    originals: &'a [String],
    /// Commit whatever happened, even an empty change.
    squash: bool,
    /// The tracked files' inode change times from before the gate ran: a file
    /// whose change time moved is staged even when its stat data says nothing.
    before_gate: &'a ChangeTimes,
}

/// Stages the checkout and commits it when anything changed (the gate's
/// writes are part of the change, docs/blueprint.md), or when `squash`
/// asks for a commit whatever happened.
///
/// Staging is what finds the change: `git add -A` refreshes the index and
/// `git diff-index --cached` then compares it with the head commit's tree,
/// which is proportional to what changed. Asking `git status` first walked
/// the whole tree a second time. Also writes the message file publish uses.
fn commit_pending(
    ctx: &Ctx,
    record: &GraftRecord,
    entry: &Integration,
    dir: &Path,
    pending: &Pending<'_>,
) -> anyhow::Result<(PathBuf, Option<String>)> {
    let message = dir.join(".git").join("GRAFT_INTEGRATE_MSG");
    std::fs::write(
        &message,
        message_for(ctx, record, entry.message.as_deref(), pending.originals),
    )?;
    // A graft with uncommitted changes gets one final commit even when
    // those changes end up identical to what already merged (docs/mcp.md):
    // the commit is the record of the operation.
    let head: graft_core::CommitId = git(dir, &["rev-parse", "HEAD"])?.parse()?;
    // What the landing's tree must hold is `HEAD` with this checkout's state
    // applied, so the comparison is against `HEAD` and not against the index:
    // a path the index already has staged against `HEAD` is part of the
    // change even when the working tree matches the index.
    let changed = time("integrate: stage", || -> anyhow::Result<Vec<PathBuf>> {
        let repo = GraftRepo::open(dir)?;
        let mut changed: Vec<PathBuf> = repo
            .changes_since(&head)?
            .into_iter()
            .map(|c| c.path)
            .collect();
        changed.extend(repo.touched_since(pending.before_gate)?);
        changed.sort();
        changed.dedup();
        Ok(changed)
    })?;
    let commit = if changed.is_empty() && !pending.squash && pending.diffs.is_empty() {
        None
    } else {
        time("integrate: commit", || {
            commit_landing(dir, &changed, &message)
        })?
    };
    Ok((message, commit))
}

/// Commits what the checkout holds over its `HEAD`: the changed paths as
/// blobs, the tree those blobs make, and one commit over `HEAD`.
///
/// Staging the way `git add` does it rehashes the whole index whenever its
/// entries fall in the index's own second, which every file of a fresh bay
/// does — 300 ms on the 10 000-file fixture for a landing that touches two
/// files. Writing the change as blobs and a tree costs only the files that
/// changed, applies the same clean filters through
/// [`graft_root::Repo::tree_with_edits`], and leaves one process
/// (`commit-tree`) where there were two.
///
/// Returns the new commit, or `None` when the message is empty and nothing
/// changed... (never: an empty change still gets its commit, which is the
/// record of the operation).
fn commit_landing(
    dir: &Path,
    changed: &[PathBuf],
    message: &Path,
) -> anyhow::Result<Option<String>> {
    let head = git(dir, &["rev-parse", "HEAD"])?;
    let tree = if changed.is_empty() {
        git(dir, &["rev-parse", &format!("{head}^{{tree}}")])?
    } else {
        let edits = time("integrate: commit edits", || {
            working_tree_edits(dir, changed)
        })?;
        let repo = graft_root::Repo::discover(dir)?;
        let base: graft_core::CommitId = head.parse()?;
        time("integrate: commit tree", || {
            repo.tree_with_edits(&base, &edits)
        })?
    };
    let new = time("integrate: commit tree-object", || {
        git(
            dir,
            &[
                "commit-tree",
                tree.as_str(),
                "-p",
                head.as_str(),
                "-F",
                &message.display().to_string(),
            ],
        )
    })?;
    // `commit-tree` writes the commit without touching a ref or the index:
    // the bay's HEAD has to follow it, or a queue's next landing builds on the
    // commit before this one, and its index has to hold the new tree, or the
    // checkout reads as dirty to anything that compares the two.
    time("integrate: commit reset", || {
        git(dir, &["update-ref", "HEAD", new.as_str(), head.as_str()])
    })?;
    Ok(Some(new))
}

/// The change in `dir`'s working tree for `paths`, as edits to its `HEAD`
/// tree: each path's content as it is on disk, its mode, or its removal.
///
/// A path the index holds as a file may now be a directory (a gate that
/// unpacks an archive over it); its files are added and the file removed.
fn working_tree_edits(dir: &Path, paths: &[PathBuf]) -> anyhow::Result<Vec<graft_root::TreeEdit>> {
    let mut edits = Vec::with_capacity(paths.len());
    for rela in paths {
        let full = dir.join(rela);
        let Ok(meta) = std::fs::symlink_metadata(&full) else {
            edits.push(graft_root::TreeEdit {
                path: rela.clone(),
                content: None,
                mode: 0,
            });
            continue;
        };
        if meta.is_dir() {
            edits.push(graft_root::TreeEdit {
                path: rela.clone(),
                content: None,
                mode: 0,
            });
            let mut stack = vec![rela.clone()];
            while let Some(base) = stack.pop() {
                for entry in std::fs::read_dir(dir.join(&base))
                    .with_context(|| format!("reading {}", dir.join(&base).display()))?
                {
                    let entry = entry?;
                    let path = base.join(entry.file_name());
                    let meta = std::fs::symlink_metadata(dir.join(&path))?;
                    if meta.is_dir() {
                        stack.push(path);
                        continue;
                    }
                    edits.push(edit_of(dir, path, &meta)?);
                }
            }
            continue;
        }
        edits.push(edit_of(dir, rela.clone(), &meta)?);
    }
    // A path that turns into a directory, or the reverse, edits both it and
    // one below it: sorting puts the removal before what replaces it.
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(edits)
}

fn edit_of(
    dir: &Path,
    path: PathBuf,
    meta: &std::fs::Metadata,
) -> anyhow::Result<graft_root::TreeEdit> {
    use std::os::unix::fs::PermissionsExt as _;
    let full = dir.join(&path);
    if meta.is_symlink() {
        let target = std::fs::read_link(&full)
            .with_context(|| format!("reading the link {}", full.display()))?;
        return Ok(graft_root::TreeEdit {
            path,
            content: Some(target.as_os_str().as_bytes().to_vec()),
            mode: 0o120_000,
        });
    }
    let content = std::fs::read(&full).with_context(|| format!("reading {}", full.display()))?;
    let mode = if meta.permissions().mode() & 0o111 != 0 {
        0o100_755
    } else {
        0o100_644
    };
    Ok(graft_root::TreeEdit {
        path,
        content: Some(content),
        mode,
    })
}

// Kept from the `git add` staging path (#129): the landing no longer stages
// that way, but the functions stay until the tree-edit path has a release of
// evidence behind it, so a revert of #128 leaves #129's fix in place.
#[allow(dead_code)]
/// Stages everything in `dir` and says whether the index now differs from
/// `HEAD`.
///
/// What changed is found by the same comparison `graft status` uses, which
/// looks at stat data and hashes only files whose metadata differs. `git add
/// -A` performs the same comparison but with racy-git conservatism: every
/// entry whose modification time falls in the whole second the index was
/// written in is rehashed, and a checkout that was just created has all of
/// its files in that second. On a 10 000-file tree that is 400-650 ms of
/// hashing per landing; here it is the handful of files that differ.
fn stage_changes(dir: &Path, before_gate: &ChangeTimes) -> anyhow::Result<bool> {
    let changed = GraftRepo::open(dir)?.changed_paths_after(Some(before_gate))?;
    if !changed.is_empty() {
        let mut input = Vec::with_capacity(changed.len() * 32);
        for path in &changed {
            input.extend_from_slice(path.as_os_str().as_bytes());
            input.push(0);
        }
        time("integrate: forget", || forget_cached_stats(dir, &changed))?;
        // `--literal-pathspecs`: a file named `*.txt` is one file.
        time("integrate: add", || {
            git_with_input(
                dir,
                &[
                    "--literal-pathspecs".as_ref(),
                    "add".as_ref(),
                    "-A".as_ref(),
                    "--pathspec-from-file=-".as_ref(),
                    "--pathspec-file-nul".as_ref(),
                ],
                &input,
            )
        })
        .with_context(|| {
            let shown: Vec<_> = changed.iter().take(5).collect();
            format!(
                "staging {} changed path{}: {shown:?}{}",
                changed.len(),
                if changed.len() == 1 { "" } else { "s" },
                if changed.len() > 5 { ", ..." } else { "" }
            )
        })?;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["diff-index", "--cached", "--quiet", "HEAD", "--"])
        .output()
        .context("running git diff-index")?;
    match out.status.code() {
        Some(0) => Ok(false),
        // 1 means "differs", which is not an error.
        Some(1) => Ok(true),
        _ => bail!(
            "git diff-index failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

// Kept from the `git add` staging path (#129): the landing no longer stages
// that way, but the functions stay until the tree-edit path has a release of
// evidence behind it, so a revert of #128 leaves #129's fix in place.
#[allow(dead_code)]
/// Drops the index's cached stat data for the changed paths that still exist,
/// so that `git add` has nothing to compare and hashes them.
///
/// `git add` leaves a file alone when the stat data it recorded for the index
/// entry matches the file, and that record keeps the inode change time in
/// whole seconds: a write that lands in the same second the entry was recorded
/// in, with its size and modification time unchanged, reads as clean to it
/// (the racy-git window). Relying on `add` alone therefore loses exactly the
/// write [`changed_paths_after`] was added to find — measured at 8 of 40
/// landings on APFS before this, each one a gate edit the sweep had reported
/// and `add` silently dropped (ADR 0069). With no entry to compare against,
/// `add` hashes the file and stages whatever byte the file holds.
///
/// A deleted path keeps its entry: `add -A` needs it to record the deletion,
/// and a path that no longer exists cannot be hidden by a stat match.
///
/// [`changed_paths_after`]: GraftRepo::changed_paths_after
fn forget_cached_stats(dir: &Path, changed: &[PathBuf]) -> anyhow::Result<()> {
    let mut present = Vec::with_capacity(changed.len() * 32);
    for path in changed {
        if std::fs::symlink_metadata(dir.join(path)).is_ok() {
            present.extend_from_slice(path.as_os_str().as_bytes());
            present.push(0);
        }
    }
    if present.is_empty() {
        return Ok(());
    }
    git_with_input(
        dir,
        &[
            "update-index".as_ref(),
            "--force-remove".as_ref(),
            "-z".as_ref(),
            "--stdin".as_ref(),
        ],
        &present,
    )
    .map(|_| ())
    .context("forgetting the index's stat data for the changed paths")
}

/// One path of `git diff-tree --raw` output: modes, blob ids and status.
struct RawChange {
    path: PathBuf,
    mode: u32,
    old_mode: Option<u32>,
    old: Option<String>,
    new: Option<String>,
    kind: ChangeKind,
}

/// The changes introduced by one commit, relative to its first parent,
/// as stored blobs.
///
/// One `git diff-tree --raw` gives every path's modes and blob ids and one
/// `git cat-file --batch` gives every blob: two processes per commit,
/// however many files it touched. Asking per file (`diff --name-only`,
/// `cat-file blob`, `ls-tree` for each mode) was five processes per file.
fn commit_diffs(dir: &Path, parent: &str, commit: &str) -> anyhow::Result<Vec<FileDiff>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--raw",
            parent,
            commit,
            "--",
        ])
        .output()?;
    anyhow::ensure!(
        out.status.success(),
        "listing commit changes failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let zero = "0".repeat(40);
    let mut fields = out.stdout.split(|b| *b == 0);
    let mut raws: Vec<RawChange> = Vec::new();
    while let Some(header) = fields.next() {
        if header.is_empty() {
            break;
        }
        let header = String::from_utf8_lossy(header);
        let mut parts = header.trim_start_matches(':').split(' ');
        let (old_mode, new_mode) = (
            parts.next().context("missing old mode")?,
            parts.next().context("missing new mode")?,
        );
        let (old, new) = (
            parts.next().context("missing old blob")?.to_owned(),
            parts.next().context("missing new blob")?.to_owned(),
        );
        let status = parts.next().context("missing status")?;
        let path = fields.next().context("missing path")?;
        let mode = u32::from_str_radix(new_mode, 8)?;
        let added = status.starts_with('A') || old == zero;
        let deleted = status.starts_with('D') || new == zero;
        raws.push(RawChange {
            path: PathBuf::from(std::ffi::OsStr::from_bytes(path)),
            mode,
            old_mode: (!added)
                .then(|| u32::from_str_radix(old_mode, 8))
                .transpose()?,
            old: (!added).then_some(old),
            new: (!deleted).then_some(new),
            kind: match (added, deleted) {
                (true, _) => ChangeKind::Added,
                (_, true) => ChangeKind::Deleted,
                _ => ChangeKind::Modified,
            },
        });
    }
    let mut wanted: Vec<String> = Vec::new();
    for raw in &raws {
        for id in raw.old.iter().chain(raw.new.iter()) {
            if !wanted.contains(id) {
                wanted.push(id.clone());
            }
        }
    }
    let blobs = if wanted.is_empty() {
        std::collections::HashMap::new()
    } else {
        git_cat_file_batch(dir, &wanted)?
    };
    let read = |id: &Option<String>| -> Option<Vec<u8>> {
        id.as_ref().and_then(|id| blobs.get(id).cloned())
    };
    Ok(raws
        .into_iter()
        .map(|raw| FileDiff {
            change: Change {
                path: raw.path,
                kind: raw.kind,
            },
            mode: raw.mode,
            old_mode: raw.old_mode,
            old: read(&raw.old),
            new: read(&raw.new),
        })
        .collect())
}

/// The contents of the blobs `ids`, read by one `git cat-file --batch`.
fn git_cat_file_batch(
    dir: &Path,
    ids: &[String],
) -> anyhow::Result<std::collections::HashMap<String, Vec<u8>>> {
    let mut input = Vec::new();
    for id in ids {
        input.extend_from_slice(id.as_bytes());
        input.push(b'\n');
    }
    let out = git_with_input(dir, &["cat-file".as_ref(), "--batch".as_ref()], &input)?;
    let mut found = std::collections::HashMap::with_capacity(ids.len());
    let mut rest = out.as_slice();
    while !rest.is_empty() {
        let Some(nl) = rest.iter().position(|b| *b == b'\n') else {
            bail!("git cat-file --batch: a header with no newline");
        };
        let header = String::from_utf8_lossy(&rest[..nl]).into_owned();
        let mut parts = header.split(' ');
        let id = parts.next().unwrap_or_default().to_owned();
        let kind = parts.next().unwrap_or_default();
        let size: usize = parts
            .next()
            .and_then(|s| s.parse().ok())
            .with_context(|| format!("git cat-file --batch: cannot read {header}"))?;
        let body = &rest[nl + 1..];
        anyhow::ensure!(body.len() >= size, "git cat-file --batch: short object");
        if kind == "blob" {
            found.insert(id, body[..size].to_vec());
        }
        rest = &body[size..];
        if rest.first() == Some(&b'\n') {
            rest = &rest[1..];
        }
    }
    Ok(found)
}

/// Runs git in `dir` with `input` on stdin; its stdout.
fn git_with_input(dir: &Path, args: &[&std::ffi::OsStr], input: &[u8]) -> anyhow::Result<Vec<u8>> {
    use std::io::Write as _;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().context("opening git input")?;
    let output = std::thread::scope(|scope| -> anyhow::Result<_> {
        let writer = scope.spawn(move || stdin.write_all(input));
        let output = child.wait_with_output()?;
        writer
            .join()
            .map_err(|_| anyhow::anyhow!("git input writer panicked"))??;
        Ok(output)
    })?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

/// The paths among `diffs` whose bytes git would change going between the
/// working tree and the repository: those with an attribute that selects a
/// filter, ident expansion or an end-of-line conversion, or any path at all
/// when `core.autocrlf` converts line endings.
///
/// One `git check-attr` call answers for every path. A repository that sets
/// no such attribute converts nothing, so the callers below skip the
/// per-file `hash-object`/`cat-file --filters` round trip entirely; that
/// round trip is how a two-file landing used to spawn eight git processes.
fn converting_paths(dir: &Path, diffs: &[FileDiff]) -> std::collections::HashSet<PathBuf> {
    let mut converting = std::collections::HashSet::new();
    if diffs.is_empty() {
        return converting;
    }
    if graft_root::Repo::discover(dir).is_ok_and(|repo| repo.converts_line_endings()) {
        converting.extend(diffs.iter().map(|d| d.change.path.clone()));
        return converting;
    }
    let mut input = Vec::new();
    for d in diffs {
        input.extend_from_slice(d.change.path.as_os_str().as_bytes());
        input.push(0);
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "check-attr",
            "--stdin",
            "-z",
            "filter",
            "ident",
            "text",
            "eol",
            "working-tree-encoding",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write as _;
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| std::io::Error::other("git check-attr has no stdin"))?;
            let writer = std::thread::spawn(move || stdin.write_all(&input));
            let out = child.wait_with_output()?;
            let _ = writer.join();
            Ok(out)
        });
    let Ok(out) = out else {
        // Cannot ask: convert everything, which is always correct.
        converting.extend(diffs.iter().map(|d| d.change.path.clone()));
        return converting;
    };
    if !out.status.success() {
        converting.extend(diffs.iter().map(|d| d.change.path.clone()));
        return converting;
    }
    let fields: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    for triple in fields.chunks(3) {
        let [path, _attr, value] = triple else {
            continue;
        };
        let value = std::str::from_utf8(value).unwrap_or("unspecified");
        // `unspecified` is the default the attribute has anyway; `unset`
        // switches a conversion off (`-text`, `-filter`).
        if value == "unspecified" || value == "unset" {
            continue;
        }
        converting.insert(PathBuf::from(std::ffi::OsStr::from_bytes(path)));
    }
    converting
}

/// Cleans the graft's working-file contents in `diffs` with the graft's
/// filters.
fn clean_with_filters(source: &Path, diffs: &mut [FileDiff]) -> anyhow::Result<()> {
    let converting = converting_paths(source, diffs);
    for diff in diffs {
        if !converting.contains(&diff.change.path) {
            continue;
        }
        let path = diff.change.path.as_os_str();
        for (contents, mode) in [
            (&mut diff.old, diff.old_mode),
            (&mut diff.new, Some(diff.mode)),
        ] {
            if mode == Some(0o120_000) {
                continue;
            }
            let Some(bytes) = contents else {
                continue;
            };
            let blob = git_with_input(
                source,
                &[
                    "hash-object".as_ref(),
                    "-w".as_ref(),
                    "--stdin".as_ref(),
                    "--path".as_ref(),
                    path,
                ],
                bytes,
            )?;
            let blob = String::from_utf8(blob)?;
            *bytes = git_with_input(
                source,
                &["cat-file".as_ref(), "blob".as_ref(), blob.trim().as_ref()],
                &[],
            )?;
        }
    }
    Ok(())
}

/// Smudges the stored contents in `diffs` with `dir`'s filters, for the
/// paths in `converting` only.
fn smudge_with_filters(
    dir: &Path,
    diffs: &mut [FileDiff],
    old: bool,
    converting: &std::collections::HashSet<PathBuf>,
) -> anyhow::Result<()> {
    for diff in diffs {
        if !converting.contains(&diff.change.path) {
            continue;
        }
        let link = if old {
            diff.old_mode == Some(0o120_000)
        } else {
            diff.mode == 0o120_000
        };
        if link {
            continue;
        }
        let path = diff.change.path.as_os_str();
        let contents = if old { &mut diff.old } else { &mut diff.new };
        if let Some(bytes) = contents {
            let blob = git_with_input(
                dir,
                &[
                    "hash-object".as_ref(),
                    "-w".as_ref(),
                    "--stdin".as_ref(),
                    "--no-filters".as_ref(),
                ],
                bytes,
            )?;
            let blob = String::from_utf8(blob)?;
            *bytes = git_with_input(
                dir,
                &[
                    "cat-file".as_ref(),
                    "--filters".as_ref(),
                    "--path".as_ref(),
                    path,
                    blob.trim().as_ref(),
                ],
                &[],
            )?;
        }
    }
    Ok(())
}

/// Merges stored contents with old sides under the current attributes and
/// new sides under the attributes the graft leaves behind.
fn apply_with_filters(dir: &Path, diffs: &[FileDiff], merger: &Merger) -> anyhow::Result<Applied> {
    let mut diffs = diffs.to_vec();
    // Which paths git would convert under the attributes in force now.
    let converting = converting_paths(dir, &diffs);
    smudge_with_filters(dir, &mut diffs, true, &converting)?;
    let (mut attributes, mut rest): (Vec<_>, Vec<_>) = diffs.into_iter().partition(|d| {
        d.change
            .path
            .file_name()
            .is_some_and(|n| n == ".gitattributes")
    });
    smudge_with_filters(dir, &mut attributes, false, &converting)?;
    let mut applied = apply(dir, &attributes, merger)?;
    if !attributes.is_empty() {
        let mut args: Vec<&std::ffi::OsStr> = vec!["add".as_ref(), "-A".as_ref(), "--".as_ref()];
        args.extend(attributes.iter().map(|d| d.change.path.as_os_str()));
        git_with_input(dir, &args, &[])?;
    }
    // The `.gitattributes` the graft lands changes what applies to the rest.
    let converting = if attributes.is_empty() {
        converting
    } else {
        converting_paths(dir, &rest)
    };
    smudge_with_filters(dir, &mut rest, false, &converting)?;
    let more = apply(dir, &rest, merger)?;
    applied.structural.extend(more.structural);
    applied.conflicts.extend(more.conflicts);
    applied.kept.extend(more.kept);
    applied.mergiraf_untried |= more.mergiraf_untried;
    Ok(applied)
}

/// A landing or dry-run summary.
fn describe_commits(commits: &[String], squash_count: Option<usize>, dry_run: bool) -> String {
    let (verb, count) = squash_count.map_or_else(
        || {
            (
                if dry_run { "would land" } else { "landing" },
                commits.len(),
            )
        },
        |count| (if dry_run { "would squash" } else { "squashed" }, count),
    );
    format!("{verb} {count} commits: {}\n", commits.join(" "))
}

/// The outcome of one request.
struct Outcome {
    state: IntegrationState,
    output: String,
    commit: Option<String>,
    commits: Vec<String>,
    /// It passed with no test gate configured.
    ungated: bool,
    /// Why it stopped, for agents (ADR 0025); `None` derives one from
    /// `state`.
    code: Option<&'static str>,
    /// What it resolved on the way in: delete/modify conflicts and dropped
    /// sidecars, shown even when it landed.
    notes: Vec<String>,
    /// What Root's checkout holds after the landing (ADR 0058).
    checkout: Option<CheckoutState>,
    /// What the landing wrote: its paths and how each changed (ADR 0080).
    landing: Option<crate::landing::Landing>,
}

impl Outcome {
    fn summary(&self) -> String {
        let mut summary = format!(
            "{} {} {}: {}\n",
            if self.state == IntegrationState::Checked {
                "would land"
            } else {
                "landed"
            },
            self.commits.len(),
            if self.commits.len() == 1 {
                "commit"
            } else {
                "commits"
            },
            self.commits.join(" ")
        );
        if let Some(line) = self
            .output
            .lines()
            .find(|line| line.starts_with("squashed ") || line.starts_with("would squash "))
        {
            let _ = writeln!(summary, "{line}");
        }
        if let Some(landing) = &self.landing {
            let _ = writeln!(summary, "landing: {}", landing.summary());
        }
        for note in &self.notes {
            let _ = writeln!(summary, "  {note}");
        }
        summary
    }

    fn stop(state: IntegrationState, output: impl Into<String>) -> Self {
        Self {
            state,
            output: output.into(),
            commit: None,
            commits: Vec::new(),
            ungated: false,
            code: None,
            notes: Vec::new(),
            checkout: None,
            landing: None,
        }
    }

    fn with_code(mut self, code: &'static str) -> Self {
        self.code = Some(code);
        self
    }

    /// The code an agent sees for this outcome.
    fn code(&self) -> &'static str {
        self.code.unwrap_or(match self.state {
            IntegrationState::Conflict => "conflict",
            IntegrationState::Landed => "landed",
            IntegrationState::Checked => "checked",
            _ => "failed",
        })
    }

    fn passed(
        state: IntegrationState,
        output: String,
        commit: Option<String>,
        spec: &IntegrateSpec,
    ) -> Self {
        Self {
            state,
            output,
            commit,
            commits: Vec::new(),
            ungated: spec.test.is_none(),
            code: None,
            notes: Vec::new(),
            checkout: None,
            landing: None,
        }
    }
}

/// Context the resolver hook gets, as files in a directory of its own
/// outside the checkout, so nothing it leaves behind can be committed.
fn write_resolver_inputs(
    ctx: &Ctx,
    record: &GraftRecord,
    info: &Path,
    head: &CommitId,
    diffs: &[FileDiff],
    task: Option<&Path>,
) -> anyhow::Result<()> {
    let graft_diff: String = diffs.iter().map(graft_root::graft::unified_diff).collect();
    std::fs::write(info.join("graft.diff"), graft_diff)?;
    let root_range = format!("{}..{}", record.base_commit, head);
    let root_diff = git(&ctx.located.record.path, &["diff", &root_range]).unwrap_or_default();
    std::fs::write(info.join("root.diff"), root_diff)?;
    let log = ctx
        .located
        .store
        .op_log(record.id)?
        .iter()
        .fold(String::new(), |mut s, r| {
            let _ = writeln!(
                s,
                "{} {} {}",
                r.seq,
                r.op.kind(),
                String::from_utf8_lossy(r.op.path())
            );
            s
        });
    std::fs::write(info.join("graft.oplog"), log)?;
    if let Some(t) = task {
        std::fs::copy(t, info.join("task.md"))
            .with_context(|| format!("reading {}", t.display()))?;
    }
    Ok(())
}

/// The shell for this request's gate: one named in `graft.toml` must
/// exist before anything is checked out or run.
fn gate_shell(spec: &IntegrateSpec) -> anyhow::Result<crate::shell::Shell> {
    crate::shell::resolve("[integrate] shell", spec.shell.as_deref())
}

/// Runs the test gate in `dir` under `shell`; an [`Outcome`] if it
/// stopped the entry.
fn gate(
    ctx: &Ctx,
    dir: &Path,
    shell: &crate::shell::Shell,
    spec: &IntegrateSpec,
    log: &mut String,
) -> anyhow::Result<Option<Outcome>> {
    let Some(test) = &spec.test else {
        log.push_str("no test gate configured ([integrate] test is not set)\n");
        return Ok(None);
    };
    let timeout = Duration::from_secs(spec.timeout_secs);
    let run = || {
        crate::run::run_scratch(
            dir,
            &scratch_homes(ctx),
            shell.program(),
            test,
            &[("GRAFT_INTEGRATE", "1")],
            timeout,
        )
    };
    let (status, tail) = time("integrate: gate", run)?;
    Ok(match status {
        Some(s) if s.success() => {
            let _ = writeln!(log, "test gate `{test}` passed");
            None
        }
        Some(s) => Some(
            Outcome::stop(
                IntegrationState::Failed,
                format!(
                    "{log}test gate `{test}` failed ({s}) under `{}`:\n{tail}{}",
                    shell.program().display(),
                    crate::shell::syntax_hint(shell, "test", "[integrate] shell", &tail)
                ),
            )
            .with_code("gate_failed"),
        ),
        None => Some(
            Outcome::stop(
                IntegrationState::Failed,
                format!(
                    "{log}test gate `{test}` timed out after {}s under `{}`:\n{tail}",
                    spec.timeout_secs,
                    shell.program().display()
                ),
            )
            .with_code("gate_failed"),
        ),
    })
}

/// Where a scratch run's writable home goes: the Root's `tmp/`, outside
/// every checkout.
fn scratch_homes(ctx: &Ctx) -> PathBuf {
    ctx.root_dir().join("tmp")
}

/// Hands remaining conflicts to the resolver hook; an [`Outcome`] if they
/// stop the entry.
#[allow(clippy::too_many_arguments)] // one call site
fn resolve(
    ctx: &Ctx,
    record: &GraftRecord,
    dir: &Path,
    head: &CommitId,
    diffs: &[FileDiff],
    applied: &Applied,
    spec: &IntegrateSpec,
    shell: &crate::shell::Shell,
    args: &IntegrateArgs,
    log: &mut String,
) -> anyhow::Result<Option<Outcome>> {
    let listed = applied
        .conflicts
        .iter()
        .fold(String::new(), |mut s, (p, why)| {
            let _ = writeln!(s, "  {}: {why}", p.display());
            s
        });
    let Some(resolver) = &spec.resolver else {
        let note = if applied.mergiraf_untried {
            format!("{NO_MERGIRAF_NOTE}\n")
        } else {
            String::new()
        };
        return Ok(Some(Outcome::stop(
            IntegrationState::Conflict,
            format!("{log}conflicts:\n{listed}{note}"),
        )));
    };
    let home = crate::run::ScratchHome::create(&scratch_homes(ctx))?;
    let info = home.dir("info")?;
    write_resolver_inputs(ctx, record, &info, head, diffs, args.task.as_deref())?;
    let paths: Vec<String> = applied
        .conflicts
        .iter()
        .map(|(p, _)| p.display().to_string())
        .collect();
    let joined = paths.join("\n");
    let info_s = info.display().to_string();
    let (status, tail) = crate::run::run_confined(
        dir,
        &home,
        shell.program(),
        resolver,
        &[
            ("GRAFT_CONFLICTS", &joined),
            ("GRAFT_INTEGRATE_INFO", &info_s),
            ("GRAFT_NAME", record.name.as_str()),
        ],
        Duration::from_secs(spec.timeout_secs),
    )?;
    let unresolved = paths
        .iter()
        .any(|p| std::fs::read(dir.join(p)).map_or(true, |b| has_markers(&b)));
    if !status.is_some_and(|s| s.success()) || unresolved {
        return Ok(Some(Outcome::stop(
            IntegrationState::Conflict,
            format!("{log}conflicts:\n{listed}resolver `{resolver}` did not resolve them:\n{tail}"),
        )));
    }
    let _ = writeln!(log, "resolver `{resolver}` resolved: {}", paths.join(", "));
    Ok(None)
}

/// A graft's changes, and the commits that made them.
type Incoming = (Vec<FileDiff>, Vec<String>);

/// Checks before merging: approvals (not of the gate when the caller
/// gave it), something to integrate, claims. The graft's changes and the
/// commits that made them, or the outcome that stops the entry.
fn preflight(
    ctx: &mut Ctx,
    record: &GraftRecord,
    spec: &IntegrateSpec,
    caller_gate: bool,
    out: &mut Output,
) -> anyhow::Result<Result<Incoming, Outcome>> {
    let checked = IntegrateSpec {
        test: if caller_gate { None } else { spec.test.clone() },
        ..spec.clone()
    };
    for (hash, what) in approvals(&checked) {
        if !ctx.located.store.is_trusted(&hash)? {
            return Ok(Err(Outcome::stop(
                IntegrationState::Failed,
                format!("{what} is not approved; review it and run `graft trust`"),
            )
            .with_code("not_approved")));
        }
    }
    let diffs = changes(ctx, record, out)?;
    let originals = original_commits(ctx, record)?;
    if diffs.is_empty() && originals.is_empty() {
        return Ok(Err(Outcome::stop(
            IntegrationState::Failed,
            "nothing to integrate: no changes since base",
        )
        .with_code("nothing_to_integrate")));
    }
    if let Some(refused) = claims_refuse(ctx, record, &diffs)? {
        return Ok(Err(
            Outcome::stop(IntegrationState::Failed, refused).with_code("claimed")
        ));
    }
    Ok(Ok((diffs, originals)))
}

/// The name of the Root's landing bay: the checkout Integrate merges into
/// and runs the gate in. It is per Root, not per graft, because every
/// landing onto a target starts from that target's head.
const BAY: &str = "landing-bay";

/// The file in the bay's git directory that says what it holds: the commit
/// it is checked out at, then `clean` or `dirty` (something ran in it since
/// and the tree may hold anything).
const BAY_STATE: &str = "GRAFT_BAY";

/// What the bay's state file said.
#[derive(Default)]
struct BayState {
    /// The commit the checkout was left at.
    head: Option<String>,
    /// A gate or resolver ran in it, so untracked or ignored files it left
    /// may still be there: they have to go before the next gate runs.
    leftover: bool,
    /// A failed attempt left it mid-flight: it has to be reset before use.
    dirty: bool,
}

/// The landing bay: the checkout under `integrate/` that Integrate merges a
/// graft's changes into, runs the test gate in and commits from.
///
/// It is kept between landings instead of being made and thrown away per
/// integrate, because making one costs a whole tree (a `git worktree add`
/// costs several times that) and throwing it away costs the same again.
/// After a landing the bay is at the commit it landed, which is the target
/// head the next landing starts from, so the next landing only has to reset
/// it (proportional to what moved) or, when the target has not moved and no
/// gate ran, not touch it at all. Anything else about its state is
/// untrusted: a bay that ran a gate, a resolver or a failed attempt is
/// cleaned first (ADR 0063).
struct Scratch {
    backend: ReflinkBackend,
    name: GraftName,
    id: GraftId,
    dir: PathBuf,
    /// The commit the checkout is at, with a clean tree.
    head: CommitId,
    /// Something ran in it since `head`: clean it before the next use.
    dirty: bool,
    /// A gate or resolver ran here and may have left untracked or ignored
    /// files behind, which `git clean` removes before the next use.
    leftover: bool,
}

impl Scratch {
    /// A brand new bay at `head`, replacing any there.
    fn create(ctx: &Ctx, head: &CommitId) -> anyhow::Result<Self> {
        let backend = ReflinkBackend::new(ctx.root_dir().join("integrate"));
        let id = GraftId::random()?;
        let name: GraftName = BAY.parse()?;
        let created = time("integrate: check out scratch tree", || {
            backend.create(
                &ctx.located.repo,
                &GraftSpec {
                    id,
                    name: &name,
                    base: head,
                    read_only: false,
                },
            )
        })?;
        git(
            &created.path,
            &["config", "--local", "core.hooksPath", "/dev/null"],
        )?;
        let scratch = Self {
            backend,
            name,
            id,
            dir: created.path,
            head: head.clone(),
            dirty: false,
            leftover: false,
        };
        // The checkout's files are already what `head` checks out under the
        // attributes in force: `create_worktree` clones a file from Root's
        // working tree only when Root's index holds the same blob, the same
        // mode and no `.gitattributes` above it changed, and writes every
        // other file through the filter pipeline. Re-checking out the whole
        // tree (`git checkout-index --all --force`) to be sure cost 590 ms of
        // the 2.6 s landing on the 10k-file fixture, and nothing it produced
        // differed.
        let mut scratch = scratch;
        scratch.begin()?;
        Ok(scratch)
    }

    /// The bay at `head`: the one already here when it is at `head` and
    /// clean, else the same one reset to `head`.
    fn open(ctx: &Ctx, head: &CommitId) -> anyhow::Result<Self> {
        let backend = ReflinkBackend::new(ctx.root_dir().join("integrate"));
        let name: GraftName = BAY.parse()?;
        let dir = backend.path(&name);
        if !dir.is_dir() {
            return Self::create(ctx, head);
        }
        let state = read_bay_state(&dir);
        if state.head.as_deref() == Some(head.as_str()) && !state.dirty {
            let mut bay = Self {
                backend,
                name,
                id: GraftId::random()?,
                dir,
                head: head.clone(),
                dirty: false,
                leftover: state.leftover,
            };
            bay.clean_leftovers()?;
            bay.begin()?;
            return Ok(bay);
        }
        let mut bay = Self {
            backend,
            name,
            id: GraftId::random()?,
            dir,
            head: head.clone(),
            dirty: state.dirty || state.head.as_deref() != Some(head.as_str()),
            leftover: state.leftover,
        };
        match bay.reset(head) {
            Ok(()) => Ok(bay),
            Err(e) => {
                // A bay we cannot reset (half-removed, not a git directory
                // any more) is worth nothing: make a new one.
                tracing::debug!(dir = %bay.dir.display(), error = %e, "resetting the landing bay failed; making a new one");
                let dir = bay.dir.clone();
                if let Err(e) = bay.remove() {
                    tracing::warn!(dir = %dir.display(), error = %e, "could not remove the landing bay");
                }
                Self::create(ctx, head)
            }
        }
    }

    /// Marks the bay in use before anything is written to it, so a landing
    /// killed halfway through leaves a bay the next one cleans rather than
    /// trusts.
    fn begin(&mut self) -> anyhow::Result<()> {
        self.dirty = true;
        self.save()
    }

    /// Removes what a gate or resolver left behind, so the next one sees a
    /// checkout of `head` and nothing else.
    fn clean_leftovers(&mut self) -> anyhow::Result<()> {
        if !self.leftover {
            return Ok(());
        }
        time("integrate: clean scratch leftovers", || {
            git(&self.dir, &["clean", "-xffdq"])
        })?;
        self.leftover = false;
        Ok(())
    }

    /// Puts the checkout back at `head` and cleans what ran in it.
    fn reset(&mut self, head: &CommitId) -> anyhow::Result<()> {
        time("integrate: reset scratch tree", || -> anyhow::Result<()> {
            git(&self.dir, &["reset", "--hard", "-q", head.as_str()])?;
            if self.dirty {
                // Everything the last gate or resolver left behind, ignored
                // files included, so the next gate sees a fresh checkout.
                git(&self.dir, &["clean", "-xffdq"])?;
            }
            Ok(())
        })?;
        self.head = head.clone();
        self.begin()
    }

    /// The checkout if it is at `head` and clean, else the bay reset to
    /// `head`.
    fn for_head(ctx: &Ctx, kept: Option<Self>, head: &CommitId) -> anyhow::Result<Self> {
        match kept {
            Some(mut s) if s.head == *head && !s.dirty => {
                s.clean_leftovers()?;
                s.begin()?;
                Ok(s)
            }
            Some(mut s) => {
                s.reset(head)?;
                Ok(s)
            }
            None => Self::open(ctx, head),
        }
    }

    /// Says what the checkout holds, for the next run.
    fn save(&self) -> anyhow::Result<()> {
        let path = self.dir.join(".git").join(BAY_STATE);
        let state = if self.dirty {
            "dirty"
        } else if self.leftover {
            "leftover"
        } else {
            "clean"
        };
        std::fs::write(&path, format!("{}\n{state}\n", self.head.as_str()))
            .with_context(|| format!("writing {}", path.display()))
    }

    /// Keeps the checkout for the next landing, recording what it holds.
    fn keep(self) -> anyhow::Result<()> {
        let this = std::mem::ManuallyDrop::new(self);
        this.save()
    }

    fn remove(self) -> anyhow::Result<()> {
        let this = std::mem::ManuallyDrop::new(self);
        time("integrate: remove scratch tree", || {
            this.backend.prune(&this.name, this.id)
        })?;
        Ok(())
    }
}

/// What the bay's state file says; any doubt makes it dirty.
fn read_bay_state(dir: &Path) -> BayState {
    let Ok(text) = std::fs::read_to_string(dir.join(".git").join(BAY_STATE)) else {
        return BayState {
            head: None,
            leftover: false,
            dirty: true,
        };
    };
    let mut lines = text.lines();
    let head = lines.next().map(str::trim).filter(|h| !h.is_empty());
    let state = lines.next().map_or("dirty", str::trim);
    BayState {
        head: head.map(str::to_owned),
        leftover: state == "leftover",
        dirty: state != "clean" && state != "leftover",
    }
}

impl Drop for Scratch {
    /// A bay left behind by a failure is marked dirty: the next landing
    /// cleans it rather than trusting it. It is never deleted, since
    /// remaking it costs a whole tree.
    fn drop(&mut self) {
        if self.dirty {
            return;
        }
        self.dirty = true;
        if let Err(e) = self.save() {
            tracing::warn!(dir = %self.dir.display(), "could not mark the landing bay dirty: {e}");
        }
    }
}

/// Clones Root's cached layers into a scratch checkout, for a resolver or
/// test gate to use. Missing layers are not built.
fn link_layers(ctx: &Ctx, head: &CommitId, dir: &Path) -> anyhow::Result<()> {
    let planned = crate::layers::Commands::new(&ctx.located.repo, head, &ctx.root_dir()).and_then(
        |commands| {
            crate::layers::plan(
                &ctx.located.repo,
                &ctx.located.store,
                &ctx.layers,
                head,
                None,
                None,
                &[],
                &commands,
            )
        },
    );
    if let Ok(planned) = planned {
        time("integrate: link layers", || {
            crate::layers::link_ready(&planned, &ctx.layers, dir)
        })?;
    }
    Ok(())
}

/// The `[integrate]` table at `head`, with this call's `--test` in place
/// of its gate for the grafts it names (then `true`). The replaced gate
/// never runs and needs no approval: a command the operator typed is not
/// repository input. The resolver still needs its approval.
fn call_spec(
    ctx: &Ctx,
    head: &CommitId,
    entry: &Integration,
    args: &IntegrateArgs,
) -> anyhow::Result<(IntegrateSpec, bool)> {
    let mut spec = spec_at(&ctx.located.repo, head)?;
    let caller = match &args.test {
        Some(test) if args.names.contains(&entry.graft_name) => {
            spec.test = Some(test.clone());
            true
        }
        _ => false,
    };
    Ok((spec, caller))
}

fn replay_parent(
    dir: &Path,
    source: &Path,
    original: &str,
    mapped: &HashMap<String, String>,
    head: &str,
) -> anyhow::Result<String> {
    let ancestry = git(source, &["rev-list", "--parents", "-n", "1", original])?;
    let mut parents = ancestry.split_whitespace().skip(1);
    let parent = parents.next().context("cannot replay a root commit")?;
    let onto = mapped.get(parent).map_or(head, String::as_str);
    git(dir, &["checkout", "--detach", onto])?;
    let others: Vec<_> = parents
        .filter_map(|p| mapped.get(p).map(String::as_str))
        .collect();
    if !others.is_empty() {
        let mut args = vec!["merge", "--no-ff", "--no-commit", "-s", "ours"];
        args.extend(others);
        git(dir, &args)?;
    }
    Ok(parent.to_owned())
}

/// What replaying the graft's commits did.
enum Replayed {
    /// The graft's history landed; whether a resolver ran in the checkout.
    History { commits: Vec<String>, ran: bool },
    /// The commit `commit` conflicted while the graft's changes as a whole
    /// merge cleanly, as `git merge` of its tip finds. The caller lands
    /// them as one commit rather than report a conflict no merge has.
    Interrupted { commit: String },
    /// Stopped: the resolver did not settle the conflicts.
    Stopped(Outcome),
}

/// Whether the graft's changes as a whole merge cleanly onto `head`: what
/// `git merge` of the graft's tip would see. Conflicts that only replaying
/// one commit at a time produces are not conflicts of the graft.
fn net_merges_cleanly(
    ctx: &Ctx,
    record: &GraftRecord,
    head: &CommitId,
    diffs: &[FileDiff],
) -> anyhow::Result<bool> {
    Ok(rebased_files(ctx, record, head, diffs)?.1.is_empty())
}

/// Preserves the graft's history in scratch, reusing objects or replaying.
#[allow(clippy::too_many_arguments)] // one call site
fn replay(
    ctx: &Ctx,
    record: &GraftRecord,
    scratch: &Scratch,
    originals: &[String],
    diffs: &[FileDiff],
    spec: &IntegrateSpec,
    args: &IntegrateArgs,
    log: &mut String,
) -> anyhow::Result<Replayed> {
    let dir = &scratch.dir;
    let head = &scratch.head;
    let source = ctx.dir(record);
    if originals.is_empty() || args.squash {
        return Ok(Replayed::History {
            commits: Vec::new(),
            ran: false,
        });
    }
    git(
        dir,
        &["fetch", "--no-tags", &source.display().to_string(), "HEAD"],
    )?;
    if head == &record.base_commit {
        git(dir, &["checkout", "--detach", "FETCH_HEAD"])?;
        return Ok(Replayed::History {
            commits: originals.to_vec(),
            ran: false,
        });
    }
    let merger = Merger::detect();
    let shell = gate_shell(spec)?;
    let mut mapped = HashMap::new();
    let mut commits = Vec::new();
    let mut ran = false;
    for original in originals {
        let parent = replay_parent(dir, &source, original, &mapped, head.as_str())?;
        let part = commit_diffs(dir, &parent, original)?;
        let applied = apply_with_filters(dir, &part, &merger)?;
        log_applied(&applied, log);
        if !applied.conflicts.is_empty() {
            // A resolver settles the commit as it is and keeps the history;
            // otherwise the graft's changes are merged as a whole, where a
            // conflict is the one `git merge` reports.
            if spec.resolver.is_none() || net_merges_cleanly(ctx, record, head, diffs)? {
                return Ok(Replayed::Interrupted {
                    commit: original.clone(),
                });
            }
            let _ = writeln!(log, "replaying {} conflicted", &original[..7]);
            if !ran {
                link_layers(ctx, head, dir)?;
                ran = true;
            }
            if let Some(stop) = resolve(
                ctx, record, dir, head, &part, &applied, spec, &shell, args, log,
            )? {
                return Ok(Replayed::Stopped(stop));
            }
        }
        git(dir, &["add", "-A"])?;
        git(
            dir,
            &[
                "commit",
                "--allow-empty",
                "--cleanup=verbatim",
                "-q",
                "-C",
                original,
            ],
        )?;
        let commit = git(dir, &["rev-parse", "HEAD"])?;
        mapped.insert(original.clone(), commit.clone());
        commits.push(commit);
    }
    Ok(Replayed::History { commits, ran })
}

/// A scratch checkout with the graft's history replayed into it, or ready
/// to take its changes as one commit.
struct Prepared {
    dir: PathBuf,
    commits: Vec<String>,
    /// The graft's changes are merged as a whole rather than replayed.
    net_only: bool,
    /// A resolver ran in the checkout, so it cannot be reused.
    ran: bool,
    /// How many commits the graft had since its base.
    originals: usize,
}

/// Replays the graft's commits into `scratch`, or decides they are merged
/// as a whole; `Err` when the entry stops here.
#[allow(clippy::too_many_arguments)] // one call site, each its own input
fn prepare(
    ctx: &mut Ctx,
    record: &GraftRecord,
    scratch: &mut Scratch,
    head: &CommitId,
    diffs: &[FileDiff],
    originals: &[String],
    spec: &IntegrateSpec,
    args: &IntegrateArgs,
    log: &mut String,
) -> anyhow::Result<Result<Prepared, Outcome>> {
    let mark = log.len();
    let mut prepared = Prepared {
        dir: scratch.dir.clone(),
        commits: Vec::new(),
        net_only: args.squash || originals.is_empty(),
        ran: false,
        originals: originals.len(),
    };
    match replay(ctx, record, scratch, originals, diffs, spec, args, log)? {
        Replayed::History { commits, ran } => {
            prepared.commits = commits;
            prepared.ran = ran;
        }
        Replayed::Stopped(stop) => return Ok(Err(stop)),
        Replayed::Interrupted { commit } => {
            let count = prepared.originals;
            log.truncate(mark);
            let _ = writeln!(
                log,
                "merging the graft's {count} commit{} one at a time conflicted (at {}), so its \
changes are merged as a whole",
                if count == 1 { "" } else { "s" },
                &commit[..7]
            );
            prepared.net_only = true;
            scratch.reset(head)?;
            prepared.dir.clone_from(&scratch.dir);
        }
    }
    Ok(Ok(prepared))
}

/// Runs one queued request, testing its final tree before landing.
#[allow(clippy::too_many_lines)] // the landing reads top to bottom
fn attempt(
    ctx: &mut Ctx,
    entry: &Integration,
    record: &GraftRecord,
    args: &IntegrateArgs,
    out: &mut Output,
    kept: &mut Option<Scratch>,
) -> anyhow::Result<Outcome> {
    let start = start_of(ctx, &entry.target, args.create_branch)?;
    let head = &start.head;
    let (spec, caller_gate) = call_spec(ctx, head, entry, args)?;
    let (diffs, originals) = match time("integrate: find changes", || {
        preflight(ctx, record, &spec, caller_gate, out)
    })? {
        Ok(d) => d,
        Err(stop) => return Ok(stop),
    };
    let (root_checked, refusal) = time("integrate: refuse", || {
        target_refusal(ctx, entry, record, &spec, args)
    })?;
    if let Some(stop) = refusal {
        return Ok(stop);
    }
    let shell = gate_shell(&spec)?;
    let mut scratch = Scratch::for_head(ctx, kept.take(), head)?;
    // What the target holds for each incoming path, read while the checkout
    // is exactly its head, before any of the graft's history goes in.
    let before = time("integrate: baselines", || baselines(&scratch.dir, &diffs))?;
    // Whether a resolver or test gate ran in the checkout: then it is
    // never reused.
    let mut ran = false;
    let result = (|scratch: &mut Scratch| -> anyhow::Result<Outcome> {
        let merger = time("integrate: merger", || {
            Ok::<_, anyhow::Error>(Merger::detect())
        })?;
        let source = ctx.dir(record);
        let mut log = String::new();
        let prepared = match time("integrate: replay", || {
            prepare(
                ctx, record, scratch, head, &diffs, &originals, &spec, args, &mut log,
            )
        })? {
            Ok(prepared) => prepared,
            Err(stop) => return Ok(stop),
        };
        let dir = prepared.dir.clone();
        ran |= prepared.ran;
        let mut pending = if prepared.net_only {
            diffs.clone()
        } else {
            time("integrate: diff the graft", || -> anyhow::Result<_> {
                Ok(GraftRepo::open(&source)?
                    .diff_since(&git(&source, &["rev-parse", "HEAD"])?.parse()?)?)
            })?
        };
        let mut commits = prepared.commits;
        time("integrate: clean filters", || {
            clean_with_filters(&source, &mut pending)
        })?;
        let applied = time("integrate: apply changes", || {
            apply_with_filters(&dir, &pending, &merger)
        })?;
        log_applied(&applied, &mut log);
        if !applied.conflicts.is_empty() {
            if spec.resolver.is_some() && !ran {
                link_layers(ctx, head, &dir)?;
                ran = true;
            }
            if let Some(stop) = resolve(
                ctx, record, &dir, head, &diffs, &applied, &spec, &shell, args, &mut log,
            )? {
                return Ok(stop);
            }
        }
        let lost = time("integrate: lost paths", || lost_paths(&before, &dir))?;
        if let Some(warning) = stale_warning(
            &lost,
            record.name.as_str(),
            &entry.target,
            &record.base_commit,
        ) {
            if !out.warnings.contains(&warning) {
                out.warnings.push(warning.clone());
            }
            let _ = writeln!(log, "{warning}");
        }
        // The gate can rewrite a tracked file in place to the same length and
        // put its modification time back, which the index's stat data cannot
        // see; the inode's change time can, so take it before the gate runs.
        let before_gate = GraftRepo::open(&dir)?.change_times()?;
        if let Some(stop) = finish_tree(ctx, head, &dir, &spec, &diffs, &mut ran, &mut log)? {
            return Ok(stop);
        }
        let (msg_path, extra) = commit_pending(
            ctx,
            record,
            entry,
            &dir,
            &Pending {
                diffs: &pending,
                originals: &originals,
                squash: args.squash,
                before_gate: &before_gate,
            },
        )?;
        let new = match &extra {
            Some(commit) => {
                commits.push(commit.clone());
                commit.clone()
            }
            None => git(&dir, &["rev-parse", "HEAD"])?,
        };
        let refname = landed_ref(&spec, &entry.target, record);
        if spec.mode == IntegrateMode::Commit
            && let Some(stop) =
                dirty_landing_refusal(ctx, &dir, &refname, &scratch.head, &new, args)?
        {
            return Ok(stop);
        }
        let count = prepared.originals;
        log.push_str(&describe_commits(
            &commits,
            args.squash.then_some(count),
            entry.dry_run,
        ));
        if entry.dry_run {
            let mut outcome = Outcome::passed(IntegrationState::Checked, log.clone(), None, &spec);
            outcome.commits = commits;
            outcome.notes = notes_of(&log);
            return Ok(outcome);
        }
        time("integrate: land", || {
            land(
                ctx,
                &dir,
                &start,
                &new,
                &entry.target,
                record,
                &spec,
                args,
                root_checked,
            )
        })?;
        let _ = writeln!(log, "landed {} on {refname}", &new[..12]);
        if spec.mode == IntegrateMode::Push {
            publish(ctx, &spec, &entry.target, record, &msg_path, &mut log)?;
        }
        // What Root's checkout holds now, so `landed` never stands alone
        // (ADR 0058), and what the landing wrote (ADR 0080).
        let landing = crate::timing::time("integrate: landing", || {
            crate::landing::Landing::between(&dir, head.as_str(), &new)
        })?;
        let paths: Vec<PathBuf> = landing.changes().iter().map(|c| c.path.clone()).collect();
        let checkout = checkout_state(&ctx.located.record.path, &new, &paths)?;
        let mut outcome = Outcome::passed(IntegrationState::Landed, log.clone(), Some(new), &spec);
        outcome.commits = commits;
        outcome.notes = notes_of(&log);
        outcome.checkout = Some(checkout);
        outcome.landing = Some(landing);
        Ok(outcome)
    })(&mut scratch);
    // Reuse only a checkout that holds exactly what just landed on the
    // target, and only in commit mode, where that is the target's head.
    let reusable = spec.mode == IntegrateMode::Commit
        && matches!(&result, Ok(o) if o.state == IntegrationState::Landed);
    if reusable
        && let Ok(Outcome {
            commit: Some(c), ..
        }) = &result
    {
        // A landing commits everything the gate wrote (docs/blueprint.md), so
        // the tree is exactly the commit it landed. Only what the gate left
        // untracked or ignored is not, and that is cleaned before the next
        // gate runs.
        scratch.head = c.parse()?;
        scratch.dirty = false;
        scratch.leftover = ran;
        scratch.save()?;
        *kept = Some(scratch);
    }
    // Anything else leaves the bay marked dirty, so the next landing
    // cleans it before using it.
    result
}

/// Makes the checkout's tree consistent (sidecars, ADR 0054) and runs the
/// test gate; an [`Outcome`] if the gate stopped the request.
fn finish_tree(
    ctx: &Ctx,
    head: &CommitId,
    dir: &Path,
    spec: &IntegrateSpec,
    diffs: &[FileDiff],
    ran: &mut bool,
    log: &mut String,
) -> anyhow::Result<Option<Outcome>> {
    time("integrate: sidecars", || {
        drop_sidecars(dir, spec, diffs, log)
    })?;
    if spec.test.is_some() && !*ran {
        link_layers(ctx, head, dir)?;
        *ran = true;
    }
    gate(ctx, dir, &gate_shell(spec)?, spec, log)
}

fn landed_ref(spec: &IntegrateSpec, target: &str, record: &GraftRecord) -> String {
    match spec.mode {
        IntegrateMode::Commit => format!("refs/heads/{target}"),
        IntegrateMode::Branch | IntegrateMode::Push => {
            format!("refs/heads/graft/{}", record.name)
        }
    }
}

/// `push` mode: pushes `graft/<name>` to the remote and, with `pr`,
/// opens a pull request into `target` with `gh`.
fn publish(
    ctx: &Ctx,
    spec: &IntegrateSpec,
    target: &str,
    record: &GraftRecord,
    message: &Path,
    log: &mut String,
) -> anyhow::Result<()> {
    let root = &ctx.located.record.path;
    let branch = format!("graft/{}", record.name);
    let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
    git(
        root,
        &["push", "-q", "--force-with-lease", &spec.remote, &refspec],
    )
    .with_context(|| format!("pushing {branch} to {}", spec.remote))?;
    let _ = writeln!(log, "pushed {branch} to {}", spec.remote);
    if !spec.pr {
        return Ok(());
    }
    let text = std::fs::read_to_string(message)?;
    let (title, body) = text.split_once('\n').unwrap_or((text.as_str(), ""));
    let gh = Command::new("gh")
        .args([
            "pr",
            "create",
            "--head",
            &branch,
            "--base",
            target,
            "--title",
            title,
            "--body",
            body.trim(),
        ])
        .current_dir(root)
        .output();
    match gh {
        Ok(o) if o.status.success() => {
            let _ = writeln!(log, "opened {}", String::from_utf8_lossy(&o.stdout).trim());
        }
        Ok(o) => {
            let _ = writeln!(
                log,
                "could not open a pull request (gh: {}); {branch} is pushed",
                String::from_utf8_lossy(&o.stderr).trim()
            );
        }
        Err(_) => {
            let _ = writeln!(
                log,
                "gh is not installed, so no pull request was opened; {branch} is pushed"
            );
        }
    }
    Ok(())
}

/// The paths of `dir`'s changes, staged or not, and with `untracked` its
/// untracked files too.
fn dirty_paths(dir: &Path, untracked: bool) -> anyhow::Result<Vec<PathBuf>> {
    // Answered from the index and stat data in process: `git status
    // --porcelain` spawns a process and walks the same tree, which the
    // landing pays on every call under `--update-checkout` whether the tree
    // turns out clean or not.
    Ok(graft_root::Repo::discover(dir)?.dirty_paths(untracked)?)
}

/// The paths landing `new` on `head` would write in Root: `dir` is a
/// checkout that holds both commits.
fn landing_paths(dir: &Path, head: &str, new: &str) -> anyhow::Result<Vec<PathBuf>> {
    Ok(crate::landing::Landing::between(dir, head, new)?
        .changes()
        .iter()
        .map(|c| c.path.clone())
        .collect())
}

/// What Root's checkout holds for a landing, which a `landed` line alone
/// cannot say (ADR 0058).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckoutState {
    /// Root's HEAD is the landed commit, whose paths are unmodified.
    Current,
    /// Root's HEAD is another commit: the landing moved a ref, not the
    /// checkout.
    NotUpdated,
    /// The landed paths are staged or modified in Root, so they are in no
    /// commit: `git log` shows the old head and a push sends nothing.
    Uncommitted(Vec<PathBuf>),
}

impl CheckoutState {
    /// The name it carries in `--json`.
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::NotUpdated => "not_updated",
            Self::Uncommitted(_) => "uncommitted",
        }
    }

    /// What to tell the operator, for a landing of `commit` on `branch`
    /// that did not reach Root's checkout; `None` when it did.
    pub(crate) fn warning(
        &self,
        root: &Path,
        branch: &str,
        commit: Option<&str>,
    ) -> Option<String> {
        let short = commit.map_or_else(String::new, |c| c[..12.min(c.len())].to_owned());
        match self {
            Self::Current => None,
            Self::Uncommitted(paths) => {
                let listed: Vec<String> =
                    paths.iter().map(|p| format!("  {}", p.display())).collect();
                Some(format!(
                    "Root holds this landing's changes staged but uncommitted in {}:\n{}\n\
                     They are in no commit, so `git log` shows the old head and `git push` sends \
                     nothing. `graft land` commits them; otherwise run `git -C {} commit`.",
                    root.display(),
                    listed.join("\n"),
                    root.display()
                ))
            }
            Self::NotUpdated => Some(format!(
                "the landing moved {branch} to {short}, but Root's checkout did not follow it; \
                 catch the checkout up with `git -C {} merge --ff-only {short}`",
                root.display()
            )),
        }
    }
}

/// What Root's checkout holds for landing `commit`, whose paths are
/// `paths` (ADR 0058).
pub(crate) fn checkout_state(
    root: &Path,
    commit: &str,
    paths: &[PathBuf],
) -> anyhow::Result<CheckoutState> {
    let uncommitted = modified_paths(root, paths)?;
    let head = git(root, &["rev-parse", "HEAD"]).unwrap_or_default();
    Ok(match (head == commit, uncommitted.is_empty()) {
        (true, true) => CheckoutState::Current,
        (true | false, false) => CheckoutState::Uncommitted(uncommitted),
        (false, true) => CheckoutState::NotUpdated,
    })
}

/// The paths of `paths` that `dir` has staged, modified or untracked.
fn modified_paths(dir: &Path, paths: &[PathBuf]) -> anyhow::Result<Vec<PathBuf>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args([
        "status",
        "--porcelain",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--",
    ]);
    cmd.args(paths);
    let out = cmd.output().context("running git status")?;
    if !out.status.success() {
        bail!(
            "git status failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|r| r.len() > 3)
        .map(|r| PathBuf::from(OsStr::from_bytes(&r[3..])))
        .collect())
}

/// The paths Root has changed that landing `new` would overwrite: exactly
/// the paths `--allow-dirty` refuses on.
fn dirty_overlap(root: &Path, dir: &Path, head: &str, new: &str) -> anyhow::Result<Vec<PathBuf>> {
    let landing: HashSet<PathBuf> = landing_paths(dir, head, new)?.into_iter().collect();
    // Untracked files count here too: the fast-forward leaves them alone
    // unless it lands that very path, which would overwrite one.
    let mut overlap: Vec<PathBuf> = dirty_paths(root, true)?
        .into_iter()
        .filter(|p| landing.contains(p))
        .collect();
    overlap.sort();
    overlap.dedup();
    Ok(overlap)
}

/// Why landing on `target`, which Root has checked out, is refused: Root's
/// working tree would fall behind (no `--update-checkout`), or has
/// changes so it cannot be fast-forwarded. Checked before any work and
/// again when landing, so a dry run predicts it.
fn checkout_refusal(
    root: &Path,
    target: &str,
    args: &IntegrateArgs,
) -> anyhow::Result<Option<Outcome>> {
    if !args.update_checkout {
        let how = crate::agent::suggest(
            "land elsewhere with --onto, or pass --update-checkout to fast-forward Root",
            "land elsewhere with onto, or pass update_checkout: true to fast-forward Root",
        );
        return Ok(Some(
            Outcome::stop(
                IntegrationState::Failed,
                format!(
                    "{target} is checked out in Root, so its working tree would fall behind; {how}"
                ),
            )
            .with_code("checkout_would_fall_behind"),
        ));
    }
    // Untracked files are left alone by a fast-forward, so only tracked
    // changes stop it.
    let dirty = time("integrate: root status", || dirty_paths(root, false))?;
    if dirty.is_empty() || args.allow_dirty {
        return Ok(None);
    }
    let listed: Vec<String> = dirty.iter().map(|p| format!("  {}", p.display())).collect();
    let how = crate::agent::suggest(
        "pass --allow-dirty to land anyway when none of those files is one being landed, or commit or stash them",
        "pass allow_dirty: true to land anyway when none of those files is one being landed, or commit or stash them",
    );
    Ok(Some(
        Outcome::stop(
            IntegrationState::Failed,
            format!(
                "Root's working tree has changes, so it cannot be fast-forwarded:\n{}\n{how}",
                listed.join("\n")
            ),
        )
        .with_code("root_not_clean"),
    ))
}

/// The half of [`checkout_refusal`] only the landing commit can answer:
/// with `--allow-dirty`, Root's changes are allowed past the refusal above
/// only if none of them is a path this integration writes. They are
/// otherwise left exactly as they were.
fn dirty_landing_refusal(
    ctx: &Ctx,
    dir: &Path,
    refname: &str,
    head: &CommitId,
    new: &str,
    args: &IntegrateArgs,
) -> anyhow::Result<Option<Outcome>> {
    if !args.allow_dirty || ctx.located.repo.head_ref()?.as_deref() != Some(refname) {
        return Ok(None);
    }
    let root = &ctx.located.record.path;
    let overlap = dirty_overlap(root, dir, head.as_str(), new)?;
    if overlap.is_empty() {
        return Ok(None);
    }
    let listed: Vec<String> = overlap
        .iter()
        .map(|p| format!("  {}", p.display()))
        .collect();
    let how = crate::agent::suggest(
        "commit or stash those files (or leave them out of the graft), then land again; --allow-dirty never discards or merges Root's uncommitted changes",
        "commit or stash those files (or leave them out of the graft), then integrate again; allow_dirty never discards or merges Root's uncommitted changes",
    );
    Ok(Some(
        Outcome::stop(
            IntegrationState::Failed,
            format!(
                "Root's uncommitted changes include {} this integration lands, so --allow-dirty cannot fast-forward them without overwriting them:\n{}\n{how}",
                if overlap.len() == 1 { "a file" } else { "files" },
                listed.join("\n")
            ),
        )
        .with_code("root_dirty_overlap"),
    ))
}

/// [`checkout_refusal`] when `entry` lands on the branch Root has checked
/// out, with whether it was asked: it walks Root's working tree, and the
/// landing need not ask again for the same request.
fn target_refusal(
    ctx: &Ctx,
    entry: &Integration,
    record: &GraftRecord,
    spec: &IntegrateSpec,
    args: &IntegrateArgs,
) -> anyhow::Result<(bool, Option<Outcome>)> {
    let checked_out = spec.mode == IntegrateMode::Commit
        && ctx.located.repo.head_ref()?.as_deref()
            == Some(landed_ref(spec, &entry.target, record).as_str());
    if !checked_out {
        return Ok((false, None));
    }
    let refusal = checkout_refusal(&ctx.located.record.path, &entry.target, args)?;
    Ok((true, refusal))
}

/// Copies commit `new` into Root and moves the ref from `head` to it, or
/// creates it for a new branch (if it still does not exist).
#[allow(clippy::too_many_arguments)] // one call site
fn land(
    ctx: &Ctx,
    scratch: &Path,
    start: &Start,
    new: &str,
    target: &str,
    record: &GraftRecord,
    spec: &IntegrateSpec,
    args: &IntegrateArgs,
    root_checked: bool,
) -> anyhow::Result<()> {
    let (head, new_branch) = (&start.head, start.new_branch);
    let root = ctx.located.record.path.clone();
    // The checkout shares Root's objects through an alternate, so what the
    // landing added is a handful of new objects (a commit, the trees on the
    // changed paths, the blobs). Copying those is a few hundred bytes each;
    // a `git push` to Root copied the same objects through receive-pack,
    // pack-objects and unpack-objects, three processes and a pack for it.
    let new_id: CommitId = new.parse()?;
    time("integrate: copy objects", || {
        ctx.located
            .repo
            .copy_objects_from(&scratch.join(".git"), &new_id)
    })?;
    (|| {
        let refname = landed_ref(spec, target, record);
        if spec.mode != IntegrateMode::Commit {
            return git(&root, &["update-ref", &refname, new]).map(drop);
        }
        let checked_out = ctx.located.repo.head_ref()?.as_deref() == Some(refname.as_str());
        if !checked_out {
            // An all-zero old value makes update-ref refuse if the branch
            // appeared meanwhile.
            let zero = "0".repeat(head.as_str().len());
            let old = if new_branch {
                zero.as_str()
            } else {
                head.as_str()
            };
            return git(&root, &["update-ref", &refname, new, old]).map(drop);
        }
        // Already refused or allowed for this request, with Root's tree
        // unchanged in between (the gate runs confined in the bay).
        if !root_checked && let Some(stop) = checkout_refusal(&root, target, args)? {
            bail!(stop.output);
        }
        if git(&root, &["rev-parse", "HEAD"])? != head.as_str() {
            bail!("{target} moved while integrating");
        }
        git(&root, &["merge", "--ff-only", "-q", new]).map(drop)
    })()
}

/// The end of a queue run: the JSON or the no-gate note, and under
/// `graft mcp` the error line when a request did not land.
fn finish(
    args: &IntegrateArgs,
    out: &mut Output,
    results: &[serde_json::Value],
    ungated: bool,
    first_failure: Option<&'static str>,
    overlaps: &[serde_json::Value],
) {
    if args.json {
        out.stdout = serde_json::json!({"results": results, "gated": !ungated, "radar": overlaps})
            .to_string()
            + "\n";
    } else if ungated {
        out.stdout.push_str(
            "note: no test gate configured; grafts land untested (set [integrate] test in graft.toml)\n",
        );
    }
    if let Some(code) = first_failure {
        let failed = results
            .iter()
            .filter(|r| r["code"] != "landed" && r["code"] != "checked")
            .count();
        crate::agent::report_failure(
            code,
            &format!(
                "{failed} of {} requests did not land; see output",
                results.len()
            ),
            None,
        );
    }
}

/// A landing that did not reach Root's checkout says so, here and in the
/// queue record, so `landed` never reads as "pushed" (ADR 0058).
fn note_checkout(ctx: &Ctx, entry: &Integration, outcome: &mut Outcome, out: &mut Output) {
    let Some(line) = outcome.checkout.as_ref().and_then(|state| {
        state.warning(
            &ctx.located.record.path,
            &entry.target,
            outcome.commit.as_deref(),
        )
    }) else {
        return;
    };
    out.warnings.push(line.clone());
    let _ = writeln!(outcome.output, "{line}");
}

/// Processes the queue in order, holding `integrate.lock`.
fn process(
    ctx: &mut Ctx,
    args: &IntegrateArgs,
    out: &mut Output,
    overlaps: &[serde_json::Value],
) -> anyhow::Result<bool> {
    let lock_path = ctx.root_dir().join("integrate.lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("opening {}", lock_path.display()))?;
    lock.lock()
        .with_context(|| format!("locking {}", lock_path.display()))?;
    ctx.located.store.requeue_running()?;
    let mut all_ok = true;
    let mut ungated = false;
    let mut kept: Option<Scratch> = None;
    let mut results = Vec::new();
    let mut first_failure: Option<&'static str> = None;
    while let Some(entry) = ctx.located.store.next_queued()? {
        ctx.located
            .store
            .set_integration(entry.id, IntegrationState::Running, "", None)?;
        let record = ctx.located.store.graft_by_id(entry.graft_id)?;
        let outcome = match record {
            Some(r) if r.state == GraftState::Live => {
                let mut o = attempt(ctx, &entry, &r, args, out, &mut kept);
                // The target moved under us: retry once from its new head.
                if matches!(&o, Err(e) if format!("{e:#}").contains("update-ref")) {
                    o = attempt(ctx, &entry, &r, args, out, &mut kept);
                }
                o.unwrap_or_else(|e| Outcome::stop(IntegrationState::Failed, format!("{e:#}")))
            }
            Some(r) => Outcome::stop(
                IntegrationState::Failed,
                format!("graft {} is {}, not live", r.name, r.state),
            ),
            None => Outcome::stop(IntegrationState::Failed, "the graft no longer exists"),
        };
        let mut outcome = outcome;
        time("integrate: note checkout", || {
            note_checkout(ctx, &entry, &mut outcome, out);
            Ok::<_, anyhow::Error>(())
        })?;
        time("integrate: record outcome", || {
            ctx.located.store.set_integration(
                entry.id,
                outcome.state,
                &outcome.output,
                outcome.commit.as_deref(),
            )
        })?;
        ungated |= outcome.ungated;
        results.push(serde_json::json!({
            "graft": entry.graft_name.as_str(),
            "target": entry.target,
            "state": outcome.state.as_str(),
            "code": outcome.code(),
            "commit": outcome.commit,
            "commits": outcome.commits,
            "commit_count": outcome.commits.len(),
            "landing": outcome.landing.as_ref().map(crate::landing::Landing::json),
            "checkout": outcome.checkout.as_ref().map(CheckoutState::as_str),
            "output": outcome.output.trim_end(),
        }));
        let short = outcome.commit.as_deref().map_or("", |c| &c[..12]);
        let _ = writeln!(
            out.stdout,
            "{:<8} {} → {} {short}",
            outcome.state.as_str(),
            entry.graft_name,
            entry.target
        );
        out.stdout.push_str(&outcome.summary());
        if outcome.state == IntegrationState::Landed {
            if args.prune {
                let pruned = crate::grafts::prune(
                    &crate::grafts::PruneArgs::forced(entry.graft_name.clone()),
                    &env_of(ctx),
                );
                if let Err(e) = pruned {
                    out.warnings.push(format!(
                        "landed {}, but pruning it failed: {e:#}",
                        entry.graft_name
                    ));
                }
            } else {
                ctx.located
                    .store
                    .set_state(entry.graft_id, GraftState::Integrated)?;
            }
        } else if outcome.state != IntegrationState::Checked {
            all_ok = false;
            first_failure.get_or_insert(outcome.code());
            for line in outcome.output.lines() {
                let _ = writeln!(out.stdout, "    {line}");
            }
        }
    }
    if let Some(s) = kept {
        s.keep()?;
    }
    finish(args, out, &results, ungated, first_failure, overlaps);
    drop(lock);
    Ok(all_ok)
}

/// How many grafts are live in this Root: how many could overlap with each
/// other.
fn live_grafts(ctx: &Ctx) -> anyhow::Result<usize> {
    Ok(ctx
        .located
        .store
        .grafts()?
        .iter()
        .filter(|g| g.state == GraftState::Live && !g.is_ref())
        .count())
}

/// An [`Environment`] for calling other commands from inside one.
fn env_of(ctx: &Ctx) -> Environment {
    Environment {
        home: Ok(ctx.home.clone()),
        config: None,
        root: Some(ctx.located.repo.workdir().to_owned()),
    }
}

/// `graft integrate`.
pub(crate) fn integrate(
    args: &IntegrateArgs,
    env: &Environment,
) -> anyhow::Result<(Output, std::process::ExitCode)> {
    let mut ctx = time("integrate: open", || open(env))?;
    let target = target_branch(&ctx, args.onto.as_deref())?;
    start_of(&ctx, &target, args.create_branch)?;
    if let Some(t) = &args.task
        && !t.is_file()
    {
        bail!("task file {} does not exist", t.display());
    }
    for n in &args.names {
        let name = parse_name(n)?;
        let record = find(&ctx.located.store, &name)?;
        crate::grafts::ensure_writable(&record, "be integrated")?;
        if record.state != GraftState::Live {
            bail!(
                "graft {name} is {}; only live grafts can be integrated",
                record.state
            );
        }
    }
    time("integrate: enqueue", || -> anyhow::Result<()> {
        for n in &args.names {
            let name = parse_name(n)?;
            let record = find(&ctx.located.store, &name)?;
            ctx.located.store.enqueue(
                record.id,
                &name,
                &target,
                args.message.as_deref(),
                args.dry_run,
            )?;
        }
        Ok(())
    })?;
    let mut out = Output::default();
    // Flag overlapping live grafts before anything lands (Radar, ADR 0016).
    // An overlap is a pair, so one live graft cannot have any, and finding
    // them costs a scan of every graft; the common case (one agent landing)
    // skips it.
    let (overlaps, lines) = if live_grafts(&ctx)? < 2 {
        (Vec::new(), Vec::new())
    } else {
        time("integrate: radar", || {
            crate::radar::overlaps_involving(&mut ctx, &args.names, &mut out)
        })?
    };
    out.warnings.extend(lines);
    let ok = time("integrate: process", || {
        process(&mut ctx, args, &mut out, &overlaps)
    })?;
    let code = if ok {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    };
    Ok((out, code))
}

/// `graft queue`, and `graft queue --prune`.
pub(crate) fn queue(args: &QueueArgs, env: &Environment) -> anyhow::Result<Output> {
    let mut ctx = open(env)?;
    let all = ctx.located.store.all_integrations()?;
    if all.is_empty() {
        let mut out = Output::stdout("The integrate queue is empty.\n".to_owned());
        if args.json {
            out.json = Some(serde_json::json!({
                "requests": [],
                "total": 0,
                "limit": args.limit,
            }));
        }
        return Ok(out);
    }
    if args.prune {
        return prune(&mut ctx, args, &all);
    }
    let recent = &all[all.len().saturating_sub(args.limit as usize)..];
    let mut s = format!(
        "{:>4}  {:<9} {:<20} {:<20} {:<12} WHEN\n",
        "ID", "STATE", "GRAFT", "TARGET", "COMMIT"
    );
    for i in recent {
        let state = if i.dry_run && i.state == IntegrationState::Queued {
            "queued*"
        } else {
            i.state.as_str()
        };
        let commit = i.commit.as_deref().map_or("", |c| &c[..12]);
        let _ = writeln!(
            s,
            "{:>4}  {state:<9} {:<20} {:<20} {commit:<12} {}",
            i.id, i.graft_name, i.target, i.updated_at
        );
        let stopped = matches!(
            i.state,
            IntegrationState::Conflict | IntegrationState::Failed
        );
        if stopped || (args.verbose && !i.output.is_empty()) {
            let lines: Vec<&str> = i.output.lines().collect();
            let shown = if args.verbose {
                &lines[..]
            } else {
                &lines[..lines.len().min(3)]
            };
            for l in shown {
                let _ = writeln!(s, "        {l}");
            }
            if !args.verbose && lines.len() > shown.len() {
                let _ = writeln!(
                    s,
                    "        ... (graft queue --verbose for all {} lines)",
                    lines.len()
                );
            }
        }
    }
    let mut out = Output::stdout(s);
    if args.json {
        out.json = Some(serde_json::json!({
            "requests": recent.iter().map(integration_json).collect::<Vec<_>>(),
            "total": all.len(),
            "limit": args.limit,
        }));
    }
    Ok(out)
}

/// One queue request as `graft queue --json` reports it.
fn integration_json(i: &Integration) -> serde_json::Value {
    serde_json::json!({
        "id": i.id,
        "state": i.state.as_str(),
        "graft": i.graft_name,
        "target": i.target,
        "commit": i.commit,
        "dry_run": i.dry_run,
        "message": i.message,
        "output": i.output,
        "enqueued_at": i.enqueued_at.to_string(),
        "updated_at": i.updated_at.to_string(),
    })
}

/// Why request `i` can never run again, or `None` if it still can (or
/// already did). A request is dead once the graft it names is gone, or is
/// no longer live: `graft integrate` refuses a graft that is not live, so
/// nothing will ever pick the request up.
fn dead_reason(ctx: &Ctx, i: &Integration) -> anyhow::Result<Option<String>> {
    if matches!(
        i.state,
        IntegrationState::Landed | IntegrationState::Checked
    ) {
        return Ok(None);
    }
    Ok(match ctx.located.store.graft_by_id(i.graft_id)? {
        None => Some("its graft no longer exists".to_owned()),
        Some(r) if r.state != GraftState::Live => {
            Some(format!("its graft is {}, not live", r.state))
        }
        Some(_) => None,
    })
}

/// `graft queue --prune`: lists what it removes, then removes it.
fn prune(ctx: &mut Ctx, args: &QueueArgs, all: &[Integration]) -> anyhow::Result<Output> {
    let mut chosen = Vec::new();
    for i in all {
        let reason = if args.all {
            "cleared by --all".to_owned()
        } else {
            match dead_reason(ctx, i)? {
                Some(reason) => reason,
                None => continue,
            }
        };
        chosen.push((i, reason));
    }
    let mut s = String::new();
    let (verb, left) = if args.dry_run {
        ("would remove", all.len())
    } else {
        for (i, _) in &chosen {
            ctx.located.store.delete_integration(i.id)?;
        }
        ("removed", all.len() - chosen.len())
    };
    if chosen.is_empty() {
        let _ = writeln!(
            s,
            "Nothing to prune: no request's graft is gone or no longer live; {} in the queue.",
            crate::grafts::plural(all.len(), "request", "requests")
        );
        let mut out = Output::stdout(s);
        if args.json {
            out.json = Some(serde_json::json!({
                "prune": true,
                "dry_run": args.dry_run,
                "removed": [],
                "removed_count": 0,
                "remaining": all.len(),
            }));
        }
        return Ok(out);
    }
    let _ = writeln!(
        s,
        "{verb} {}:",
        crate::grafts::plural(chosen.len(), "request", "requests")
    );
    for (i, reason) in &chosen {
        let _ = writeln!(
            s,
            "{:>4}  {:<9} {:<20} {:<20} {reason}",
            i.id,
            i.state.as_str(),
            i.graft_name,
            i.target
        );
    }
    let _ = writeln!(
        s,
        "{} left in the queue.",
        crate::grafts::plural(left, "request", "requests")
    );
    let mut out = Output::stdout(s);
    if args.json {
        out.json = Some(serde_json::json!({
            "prune": true,
            "dry_run": args.dry_run,
            "removed": chosen.iter().map(|(i, reason)| serde_json::json!({
                "id": i.id,
                "state": i.state.as_str(),
                "graft": i.graft_name,
                "target": i.target,
                "reason": reason,
            })).collect::<Vec<_>>(),
            "removed_count": chosen.len(),
            "remaining": if args.dry_run { all.len() } else { all.len() - chosen.len() },
        }));
    }
    Ok(out)
}

/// The files `range` changed in Root (paths relative to the top level).
pub(crate) fn changed_in_root(
    root: &Path,
    from: &CommitId,
    to: &CommitId,
) -> anyhow::Result<Vec<PathBuf>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            from.as_str(),
            to.as_str(),
        ])
        .output()
        .context("running git diff")?;
    if !out.status.success() {
        bail!(
            "git diff failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| graft_core::path_from_bytes(p.to_vec()))
        .collect())
}

/// One line about a delete/modify the merge resolved by keeping the
/// change, for a rebase (ADR 0054).
fn kept_line(path: &Path, side: DeletedIn) -> String {
    format!(
        "kept {}: {}; {}",
        path.display(),
        side.describe(),
        match side {
            DeletedIn::Graft => "the graft has Root's version",
            DeletedIn::Root => "the graft keeps its version",
        }
    )
}

/// One line about a sidecar a rebase's deletions leave behind, named by
/// what was done with it (ADR 0054).
fn sidecar_line(policy: SidecarPolicy, sidecar: &Path, file: &Path) -> String {
    match policy {
        SidecarPolicy::Drop => format!(
            "sidecar dropped with {}: {}",
            file.display(),
            sidecar.display()
        ),
        SidecarPolicy::Report => format!(
            "sidecar left behind by {}: {} ([integrate] sidecars = \"report\")",
            file.display(),
            sidecar.display()
        ),
    }
}

/// The sidecars a rebase of `record` onto `head` leaves stale in `view`:
/// the files the graft's own deletions and Root's deletions leave behind.
fn rebase_sidecars(
    located: &graft_store::registry::Located,
    record: &GraftRecord,
    head: &CommitId,
    diffs: &[FileDiff],
    view: &Path,
) -> anyhow::Result<Vec<(PathBuf, PathBuf)>> {
    let mut deleted: std::collections::BTreeSet<PathBuf> = diffs
        .iter()
        .filter(|d| d.new.is_none())
        .map(|d| d.change.path.clone())
        .collect();
    let changed: std::collections::BTreeSet<PathBuf> =
        diffs.iter().map(|d| d.change.path.clone()).collect();
    for path in changed_in_root(&located.record.path, &record.base_commit, head)? {
        if !changed.contains(&path) && !located.repo.tree_has(head, &path)? {
            deleted.insert(path);
        }
    }
    Ok(crate::sidecars::left_behind(
        view,
        &deleted,
        &changed,
        |_| true,
    ))
}

/// Drops the sidecars a git-backed rebase's deletions leave behind in
/// `dir`, only ever a file the index tracks, and says so in `notes`
/// (ADR 0054).
fn rebase_drop_sidecars(
    dir: &Path,
    policy: SidecarPolicy,
    root_deleted: &std::collections::BTreeSet<PathBuf>,
    diffs: &[FileDiff],
    notes: &mut Vec<String>,
) -> anyhow::Result<()> {
    let tracked = tracked_files(dir)?;
    let mut deleted = root_deleted.clone();
    for d in diffs {
        if std::fs::symlink_metadata(dir.join(&d.change.path)).is_err() {
            deleted.insert(d.change.path.clone());
        }
    }
    let changed: std::collections::BTreeSet<PathBuf> =
        diffs.iter().map(|d| d.change.path.clone()).collect();
    for (sidecar, file) in
        crate::sidecars::left_behind(dir, &deleted, &changed, |p| tracked.contains(p))
    {
        notes.push(sidecar_line(policy, &sidecar, &file));
        if policy == SidecarPolicy::Drop {
            match std::fs::remove_file(dir.join(&sidecar)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(e).with_context(|| format!("removing {}", sidecar.display()));
                }
            }
        }
    }
    Ok(())
}

/// Writes what a rebase did to files besides moving the graft: the
/// delete/modify files it kept, the sidecars it dropped, and any conflict
/// left to resolve.
fn rebase_notes(out: &mut Output, notes: &[String]) {
    let (kept, rest): (Vec<_>, Vec<_>) = notes.iter().partition(|n| n.starts_with("kept "));
    let (sidecars, conflicts): (Vec<_>, Vec<_>) =
        rest.into_iter().partition(|n| n.starts_with("sidecar "));
    if !kept.is_empty() {
        let _ = writeln!(out.stdout, "Kept (a change wins over a deletion):");
        for k in kept {
            let _ = writeln!(out.stdout, "  {k}");
        }
    }
    if !sidecars.is_empty() {
        let _ = writeln!(out.stdout, "Sidecars:");
        for s in sidecars {
            let _ = writeln!(out.stdout, "  {s}");
        }
    }
    if !conflicts.is_empty() {
        let _ = writeln!(
            out.stdout,
            "Conflicts to resolve in the graft (marked with <<<<<<<):"
        );
        for c in conflicts {
            let _ = writeln!(out.stdout, "  {c}");
        }
    }
}

/// The files `dir`'s git index tracks, relative to its top level.
fn tracked_files(dir: &Path) -> anyhow::Result<std::collections::BTreeSet<PathBuf>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["ls-files", "-z"])
        .output()
        .context("running git ls-files")?;
    anyhow::ensure!(
        out.status.success(),
        "git ls-files failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| graft_core::path_from_bytes(p.to_vec()))
        .collect())
}

/// Each file `diffs` changed, merged against `head`, as it should be after
/// a rebase; and what to tell people about it: kept delete/modify files
/// and the conflicts that remain.
fn rebased_files(
    ctx: &Ctx,
    record: &GraftRecord,
    head: &CommitId,
    diffs: &[FileDiff],
) -> anyhow::Result<(Vec<graft_fs::RebasedFile>, Vec<String>)> {
    use graft_store::delta::Entry;
    let delta = ctx.located.store.delta(record.id)?;
    let scratch = ctx.root_dir().join("integrate");
    std::fs::create_dir_all(&scratch)?;
    let merger = Merger::detect();
    let mut files = Vec::new();
    let mut notes = Vec::new();
    for d in diffs {
        let path = graft_core::path_to_bytes(&d.change.path);
        let ours = ctx.located.repo.read_file_at(head, &d.change.path)?;
        let (link, mode) = match delta.get(&path) {
            Some(Entry::Symlink { .. }) => (true, 0),
            Some(Entry::File { mode, .. }) => (false, *mode),
            _ => (false, 0o644),
        };
        let contents = if link {
            if ours.as_deref() != d.old.as_deref() && ours.as_deref() != d.new.as_deref() {
                notes.push(format!(
                    "{}: a symlink changed in both Root and the graft (the graft's is kept)",
                    d.change.path.display()
                ));
            }
            d.new.clone()
        } else {
            match merger.merge(
                &d.change.path,
                d.old.as_deref(),
                ours.as_deref(),
                d.new.as_deref(),
                &scratch,
            )? {
                Merged::Clean { contents, .. } => contents,
                Merged::Kept { contents, side } => {
                    notes.push(kept_line(&d.change.path, side));
                    Some(contents)
                }
                Merged::Conflict { markers, reason } => {
                    notes.push(format!("{}: {reason}", d.change.path.display()));
                    markers.or_else(|| d.new.clone())
                }
            }
        };
        files.push(graft_fs::RebasedFile {
            path,
            contents,
            link,
            mode,
        });
    }
    Ok((files, notes))
}

/// `graft rebase` of a virtual graft: its changes are merged against the
/// new head and journaled as a new op log epoch over it (ADR 0017).
fn rebase_virtual(
    ctx: &mut Ctx,
    record: &GraftRecord,
    target: &str,
    head: &CommitId,
    sidecars: SidecarPolicy,
    json: bool,
) -> anyhow::Result<Output> {
    let name = &record.name;
    let mut out = Output::default();
    let mut client = crate::grafts::daemon(&ctx.home, &mut out)?;
    let root_id = ctx.located.record.id;
    let mounted = client
        .mounts()?
        .iter()
        .any(|m| m.root == root_id.to_string() && m.graft == name.as_str());
    if mounted {
        client.sync(&root_id, name)?;
    }
    let diffs = changes(ctx, record, &mut out)?;
    let (mut files, mut notes) = rebased_files(ctx, record, head, &diffs)?;
    // Read beside the old view, which is still mounted: the files this
    // rebase's deletions leave behind (ADR 0054).
    let view = ctx.backend.path(&record.name);
    for (sidecar, file) in rebase_sidecars(&ctx.located, record, head, &diffs, &view)? {
        notes.push(sidecar_line(sidecars, &sidecar, &file));
        if sidecars == SidecarPolicy::Drop {
            files.push(graft_fs::RebasedFile {
                path: graft_core::path_to_bytes(&sidecar),
                contents: None,
                link: false,
                mode: 0o644,
            });
        }
    }
    // The old view must go before the delta changes under it.
    let unmounted = client.unmount(&root_id, name)?;
    if unmounted.lazy {
        let remounted = client.mount(&root_id, name);
        bail!(
            "graft {name} is in use (files are open in it), so it was not rebased{}; close them and retry",
            remounted
                .err()
                .map(|e| format!(" and could not be remounted: {e}"))
                .unwrap_or_default()
        );
    }
    let result = (|| -> anyhow::Result<()> {
        let objects = graft_root::tree::ObjectStore::open(&ctx.located.repo);
        let layers = graft_fs::layer_mounts(&ctx.located.store, &ctx.root_dir(), record.id)?;
        let blobs = graft_store::blobs::BlobStore::new(ctx.root_dir().join("blobs"));
        let now = graft_core::Timestamp::now();
        let ops = graft_fs::rebase_ops(&objects, head, layers, &files, &blobs, now)?;
        ctx.located.store.rebase(record.id, head, now, &ops)?;
        ctx.located.repo.pin(record.id, head, name)?;
        Ok(())
    })();
    let mount = client.mount(&root_id, name);
    result?;
    let mount = mount.with_context(|| format!("remounting graft {name} after the rebase"))?;
    // The graft's .git (if it has one yet) moves to the new head too.
    if crate::virtual_grafts::has_git(&ctx.located, &ctx.root_dir(), &mount, record) {
        git(&mount, &["reset", "-q", "--mixed", head.as_str()])?;
    } else if ctx.located.repo.registration(name, &mount).is_some() {
        // Registered, but its index is not built yet: it will be built
        // from the new base, so its branch must be there too (ADR 0036).
        ctx.located.repo.move_live_branch(name, head)?;
    }
    let _ = writeln!(
        out.stdout,
        "Rebased graft {name} onto {target} ({})",
        head.short(7)
    );
    rebase_notes(&mut out, &notes);
    if json {
        out.json = Some(serde_json::json!({
            "graft": name.as_str(),
            "target": target,
            "base": head.as_str(),
            "already_based": false,
            "rebased": true,
            "notes": notes,
        }));
    }
    Ok(out)
}

/// Whether Root's commit `commit` is in the history of `head`.
fn is_ancestor(ctx: &Ctx, commit: &str, head: &CommitId) -> bool {
    git(
        &ctx.located.record.path,
        &["merge-base", "--is-ancestor", commit, head.as_str()],
    )
    .is_ok()
}

/// `graft reopen`: returns a landed graft to `Live` and moves it onto the
/// branch it landed on, so the next `graft integrate` lands only what
/// changed since (ADR 0052).
pub(crate) fn reopen(args: &ReopenArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let mut ctx = open(env)?;
    let record = reopenable(&ctx, &name)?;
    let landed = ctx
        .located
        .store
        .last_landed(record.id)?
        .with_context(|| format!("graft {name} has no landed integration to reopen from"))?;
    let commit = landed
        .commit
        .clone()
        .with_context(|| format!("the integration that landed graft {name} recorded no commit"))?;
    let target = args.onto.clone().unwrap_or_else(|| landed.target.clone());
    let head = branch_head(&ctx, &target).with_context(|| {
        format!(
            "finding the branch graft {name} landed on ({target}); pass --onto with the branch to reopen on"
        )
    })?;
    let merged = is_ancestor(&ctx, &commit, &head);
    let path = ctx.dir(&record);
    if !path.is_dir() {
        bail!(
            "graft {name}'s working tree is gone ({}); there is nothing left to continue",
            path.display()
        );
    }
    let moved = head != record.base_commit;
    ctx.located.store.set_state(record.id, GraftState::Live)?;
    if moved && let Err(e) = move_to(&mut ctx, &record, &target, false) {
        let _ = ctx
            .located
            .store
            .set_state(record.id, GraftState::Integrated);
        return Err(e);
    }
    let record = ctx.located.store.graft_by_id(record.id)?.unwrap_or(record);
    let mut sink = Output::default();
    let changed = changes(&ctx, &record, &mut sink)?.len();
    let text = reopened_report(&record, &target, &commit, merged, changed);
    Ok(Output::stdout(text).json_if(args.json, || {
        serde_json::json!({
            "name": name.as_str(),
            "target": target,
            "base": record.base_commit.as_str(),
            "landed": commit,
            "merged": merged,
            "moved": moved,
            "changed": changed,
        })
    }))
}

/// The graft `graft reopen` acts on: an existing graft that has landed.
fn reopenable(ctx: &Ctx, name: &GraftName) -> anyhow::Result<GraftRecord> {
    let Some(record) = ctx.located.store.graft(name)? else {
        if ctx.located.store.pruned_graft(name)?.is_some() {
            bail!("graft {name} was pruned; if its directory still exists, `graft adopt` it again");
        }
        return find(&ctx.located.store, name);
    };
    match record.state {
        GraftState::Integrated => Ok(record),
        GraftState::Live => bail!(
            "graft {name} is already live; edit it and `graft integrate {name}` lands the changes"
        ),
        GraftState::Pruned => {
            bail!("graft {name} was pruned; if its directory still exists, `graft adopt` it again")
        }
        GraftState::Created => bail!("graft {name} was never fully created"),
    }
}

/// What `graft reopen` prints.
fn reopened_report(
    record: &GraftRecord,
    target: &str,
    commit: &str,
    merged: bool,
    changed: usize,
) -> String {
    let name = &record.name;
    let base = &record.base_commit;
    let mut text = format!(
        "Reopened graft {name}: integrated → live on {target} ({})\n",
        &commit[..7]
    );
    let _ = writeln!(
        text,
        "  {}",
        if merged {
            format!(
                "its landed commit {} is in {target}'s history, so only what changed after landing is its next delta",
                &commit[..7]
            )
        } else {
            format!(
                "its landed commit {} is not in {target}'s history (it landed on a branch of its own), so that whole range is still its delta",
                &commit[..7]
            )
        }
    );
    let _ = writeln!(
        text,
        "  {}",
        if changed == 0 {
            "nothing changed since it landed; edit the graft and `graft integrate` lands the changes"
                .to_owned()
        } else {
            format!(
                "{changed} {} differ from its base {}; `graft integrate` lands them",
                if changed == 1 { "file" } else { "files" },
                base.short(7)
            )
        }
    );
    text
}

/// `graft rebase`: moves a graft onto the target's head.
pub(crate) fn rebase(args: &RebaseArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let mut ctx = open(env)?;
    let record = find(&ctx.located.store, &name)?;
    if record.state != GraftState::Live {
        bail!(
            "graft {name} is {}; only live grafts can be rebased",
            record.state
        );
    }
    crate::grafts::ensure_writable(&record, "be rebased")?;
    let target = target_branch(&ctx, args.onto.as_deref())?;
    move_to(&mut ctx, &record, &target, args.json)
}

/// Moves live graft `record` onto the head of `target`: `graft rebase`, and
/// the step `graft reopen` takes to bring a landed graft forward.
#[allow(clippy::too_many_lines)] // rebase steps and their JSON results together
fn move_to(
    ctx: &mut Ctx,
    record: &GraftRecord,
    target: &str,
    json: bool,
) -> anyhow::Result<Output> {
    let name = &record.name;
    let head = branch_head(ctx, target)?;
    if head == record.base_commit {
        let mut out = Output::stdout(format!(
            "graft {name} is already based on {target} ({})\n",
            head.short(7)
        ));
        if json {
            out.json = Some(serde_json::json!({
                "graft": name.as_str(),
                "target": target,
                "base": head.as_str(),
                "already_based": true,
                "rebased": false,
                "notes": [],
            }));
        }
        return Ok(out);
    }
    let sidecars = spec_at(&ctx.located.repo, &head)?.sidecars;
    if record.backend.is_virtual() {
        return rebase_virtual(ctx, record, target, &head, sidecars, json);
    }
    let mut out = Output::default();
    let dir = ctx.dir(record);
    let diffs = changes(ctx, record, &mut out)?;
    let touched: std::collections::BTreeSet<&PathBuf> =
        diffs.iter().map(|d| &d.change.path).collect();
    // First bring every file Root changed and the graft did not to the new
    // head, then merge the graft's own changes over the new head's files.
    let mut from_head = Vec::new();
    let mut root_deleted = std::collections::BTreeSet::new();
    for path in changed_in_root(&ctx.located.record.path, &record.base_commit, &head)? {
        if touched.contains(&path) {
            continue;
        }
        if ctx.located.repo.tree_has(&head, &path)? {
            from_head.push(path);
        } else {
            write_entry(&dir.join(&path), None, false)?;
            root_deleted.insert(path);
        }
    }
    // git checks them out with their modes, symlinks and filters.
    for chunk in from_head.chunks(200) {
        let mut cmd = vec!["checkout".to_owned(), head.to_string(), "--".to_owned()];
        cmd.extend(chunk.iter().map(|p| p.display().to_string()));
        let args: Vec<&str> = cmd.iter().map(String::as_str).collect();
        git(&dir, &args)?;
    }
    let scratch = ctx.root_dir().join("integrate");
    std::fs::create_dir_all(&scratch)?;
    let merger = Merger::detect();
    let mut notes = Vec::new();
    for d in &diffs {
        let ours = ctx.located.repo.read_file_at(&head, &d.change.path)?;
        let result = merger.merge(
            &d.change.path,
            d.old.as_deref(),
            ours.as_deref(),
            d.new.as_deref(),
            &scratch,
        )?;
        let target_path = dir.join(&d.change.path);
        match result {
            Merged::Clean {
                contents: Some(b), ..
            } => std::fs::write(&target_path, b)?,
            Merged::Clean { contents: None, .. } => {
                let _ = std::fs::remove_file(&target_path);
            }
            Merged::Kept { contents, side } => {
                std::fs::write(&target_path, contents)?;
                notes.push(kept_line(&d.change.path, side));
            }
            Merged::Conflict { markers, reason } => {
                if let Some(m) = markers {
                    std::fs::write(&target_path, m)?;
                }
                notes.push(format!("{}: {reason}", d.change.path.display()));
            }
        }
    }
    rebase_drop_sidecars(&dir, sidecars, &root_deleted, &diffs, &mut notes)?;
    // Move the graft's git state and record to the new base.
    git(&dir, &["reset", "-q", "--mixed", head.as_str()])?;
    ctx.located.repo.pin(record.id, &head, name)?;
    ctx.located.store.set_base(record.id, &head)?;
    let _ = writeln!(
        out.stdout,
        "Rebased graft {name} onto {target} ({})",
        head.short(7)
    );
    rebase_notes(&mut out, &notes);
    if json {
        out.json = Some(serde_json::json!({
            "graft": name.as_str(),
            "target": target,
            "base": head.as_str(),
            "already_based": false,
            "rebased": true,
            "notes": notes,
        }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_leftover_markers() {
        assert!(has_markers(
            b"a\n<<<<<<< Root\nb\n=======\nc\n>>>>>>> graft\n"
        ));
        assert!(!has_markers(b"a\n<<<< not a marker\n"));
    }
}
