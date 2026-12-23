//! `graft ref`: the read-only graft of one revision (ADR 0081).
//!
//! `graft ref origin/main` serves the commit `origin/main` resolves to as a
//! second tree to run beside the first one — to find out whether a failure
//! is pre-existing, or to look at a delta against a pristine base. The graft
//! is keyed by the resolved sha, so the same revision gives the same path
//! (cheap, and idempotent) and a ref that has moved gives a new one, leaving
//! the old graft exactly as it was.

use std::path::PathBuf;

use anyhow::{Context, bail};
use graft_core::{BackendKind, CommitId, GraftName};
use graft_fs::FsBackend as _;
use graft_fs::ReflinkBackend;
use graft_store::GraftRecord;

use crate::grafts::{self, Ctx};
use crate::layers;
use crate::{Environment, Output};

/// The prefix of a ref graft's name.
const PREFIX: &str = "ref-";

/// The name of the ref graft serving `base`: the first 12 characters of the
/// resolved sha.
pub(crate) fn ref_name(base: &CommitId) -> anyhow::Result<GraftName> {
    let sha = base.as_str();
    Ok(format!("{PREFIX}{}", sha.get(..12).unwrap_or(sha)).parse()?)
}

/// Arguments for `graft ref`.
#[derive(Debug, clap::Args)]
pub(crate) struct RefArgs {
    /// The revision to serve: a branch, tag or commit as `git rev-parse`
    /// accepts (`origin/main`, `v0.3.0`, a sha).
    #[arg(default_value = "origin/HEAD")]
    rev: String,
    /// Also serve these git-ignored directories of Root's working tree,
    /// read-only and without copying them (e.g. `web/node_modules`), so the
    /// revision's tests can run. A matching layer is skipped; nested
    /// overlaps with each other or with a layer are refused.
    #[arg(long, value_name = "PATHS", value_delimiter = ',')]
    clone_ignored: Vec<String>,
    /// Print JSON: `{ref, base, name, path, created, backend, read_only,
    /// state, layers: [{path, status, key}], overlays: [path]}`.
    #[arg(long)]
    json: bool,
}

/// A ref graft, ready to be read.
pub(crate) struct RefGraft {
    /// Its record.
    pub(crate) record: GraftRecord,
    /// Its mount point.
    pub(crate) path: PathBuf,
    /// Whether this call created it (rather than finding it there).
    pub(crate) created: bool,
    /// Its layers, as this call applied them; empty when it already existed.
    pub(crate) layers: Vec<layers::Applied>,
}

impl RefGraft {
    /// The summary `graft ref` prints on stderr.
    pub(crate) fn describe(&self) -> String {
        let rev = self.record.reference.as_deref().unwrap_or("a revision");
        format!(
            "read-only view of {rev} at {} ({})",
            self.record.base_commit.short(12),
            self.record.name
        )
    }
}

/// The revision `rev` resolves to, or a refusal naming it.
pub(crate) fn resolve(ctx: &Ctx, rev: &str) -> anyhow::Result<CommitId> {
    ctx.located.repo.resolve_commit(rev).map_err(|e| {
        crate::agent::coded(
            "bad_revision",
            format!("{rev} does not resolve to a commit: {e}"),
            Some("pass a branch, tag or commit this repository has, e.g. `origin/main`".to_owned()),
        )
    })
}

/// The ref graft for `rev`, created if it is not there yet.
///
/// # Errors
///
/// If the revision does not resolve, the platform has no virtual filesystem,
/// the name is taken by something that is not a ref graft, an existing ref
/// graft for this commit was made with different `--clone-ignored` paths, or
/// creating the graft fails.
pub(crate) fn ensure(
    env: &Environment,
    rev: &str,
    clone_ignored: &[String],
    out: &mut Output,
) -> anyhow::Result<RefGraft> {
    let mut ctx = grafts::open(env)?;
    let base = resolve(&ctx, rev)?;
    let name = ref_name(&base)?;
    if let Some(record) = ctx.located.store.graft(&name)? {
        return existing(&ctx, record, rev, clone_ignored);
    }
    hold_before_create()?;
    create(&mut ctx, &name, rev, &base, clone_ignored, out)
}

/// Test hook, set by `tests/e2e/refs.rs`: a directory to park in between
/// finding no graft for this name and inserting one, so a test can let
/// another `graft ref` create it in between. The process writes `checked`
/// there and waits for `go`, at most 30 s. Unset in every other run.
const RACE_HOLD_ENV: &str = "GRAFT_TEST_REF_RACE_HOLD";

/// Waits in `$GRAFT_TEST_REF_RACE_HOLD` when the test hook is set.
fn hold_before_create() -> anyhow::Result<()> {
    let Some(dir) = std::env::var_os(RACE_HOLD_ENV) else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    std::fs::write(dir.join("checked"), b"")
        .with_context(|| format!("writing {}", dir.join("checked").display()))?;
    let go = dir.join("go");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !go.exists() {
        if std::time::Instant::now() > deadline {
            bail!("{} was not written within 30 s", go.display());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

/// The ref graft that is already recorded, mounted if it is not.
fn existing(
    ctx: &Ctx,
    record: GraftRecord,
    rev: &str,
    clone_ignored: &[String],
) -> anyhow::Result<RefGraft> {
    if !record.is_ref() {
        bail!(
            "a graft named {} already exists and is not a read-only ref graft; prune it (`graft prune {}`) to let `graft ref` use that name",
            record.name,
            record.name
        );
    }
    let asked = grafts::check_clone_ignored(ctx.located.repo.workdir(), clone_ignored)?;
    if asked != record.overlays {
        bail!(
            "graft {} already serves {} with different --clone-ignored paths ({}); prune it (`graft prune {}`) to make it again",
            record.name,
            record.base_commit.short(12),
            shown(&record.overlays),
            record.name
        );
    }
    let mut quiet = Output::default();
    let mut client = grafts::daemon(&ctx.home, &mut quiet)?;
    let path = client
        .mount(&ctx.located.record.id, &record.name)
        .with_context(|| format!("mounting graft {}", record.name))?;
    tracing::debug!(ref = rev, graft = %record.name, "reused a ref graft");
    Ok(RefGraft {
        record,
        path,
        created: false,
        layers: Vec::new(),
    })
}

/// `paths`, or `none` when there are none.
fn shown(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return "none".to_owned();
    }
    paths
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Creates the ref graft for `base`: a record, a pin, its layers from the
/// shared cache, and graftd's read-only mount.
fn create(
    ctx: &mut Ctx,
    name: &GraftName,
    rev: &str,
    base: &CommitId,
    clone_ignored: &[String],
    out: &mut Output,
) -> anyhow::Result<RefGraft> {
    let Some(kind) = BackendKind::platform_virtual() else {
        return Err(crate::agent::coded(
            "needs_virtual_fs",
            format!(
                "{} needs a virtual filesystem to make its tree read-only: fuse on Linux, nfs on macOS. {} has neither, so a read-only baseline cannot be served here",
                crate::agent::suggest("`graft ref`", "graft_ref"),
                std::env::consts::OS
            ),
            Some(
                crate::agent::suggest(
                    "read the revision from a git worktree of Root instead, or run graft on Linux with fuse",
                    "graft_compare and graft_ref are unavailable on this machine; run the command with graft_run in a graft and beside it in a git worktree if exactness matters",
                )
                .to_owned(),
            ),
        ));
    };
    let overlays = grafts::check_clone_ignored(ctx.located.repo.workdir(), clone_ignored)?;
    let mut client = grafts::daemon(&ctx.home, out)?;
    let record = match ctx
        .located
        .store
        .create_ref_graft(name, base, kind, rev, &overlays)
    {
        Ok(record) => record,
        // Another `graft ref` of this revision inserted the same name
        // between this call's lookup and its insert. A ref graft is keyed
        // by its commit, so the one that won is what this call asked for;
        // anything else took the name, and that is the caller's to know
        // (KHA-20).
        Err(graft_store::StoreError::NameTaken { .. }) => {
            return lost_race(ctx, name, rev, base, clone_ignored);
        }
        Err(e) => return Err(e.into()),
    };
    let applied = match apply_layers(ctx, &record, Some(rev)) {
        Ok(applied) => applied,
        Err(e) => {
            release(ctx, &record);
            return Err(e.context(format!("creating ref graft {name}")));
        }
    };
    let path = match client.mount(&ctx.located.record.id, name) {
        Ok(path) => path,
        Err(e) => {
            release(ctx, &record);
            return Err(anyhow::anyhow!(
                "graft {name} is recorded but graftd could not mount it: {e}"
            ));
        }
    };
    Ok(RefGraft {
        record,
        path,
        created: true,
        layers: applied,
    })
}

/// `name` was taken while this call was creating it: serve that graft when
/// it is the same revision's, and say which one took the name otherwise.
fn lost_race(
    ctx: &Ctx,
    name: &GraftName,
    rev: &str,
    base: &CommitId,
    clone_ignored: &[String],
) -> anyhow::Result<RefGraft> {
    let Some(taken) = ctx.located.store.graft(name)? else {
        return Err(crate::agent::coded(
            "name_taken",
            format!("graft {name} was created and pruned again while this graft was being created"),
            Some("run the same command again".to_owned()),
        ));
    };
    if taken.is_ref() && taken.base_commit == *base {
        return existing(ctx, taken, rev, clone_ignored);
    }
    Err(crate::agent::coded(
        "name_taken",
        format!(
            "graft {name} was created for another revision ({}) while this one was being created",
            taken.base_commit.short(12)
        ),
        Some(format!(
            "prune it (`graft prune {name}`) to let `graft ref` use that name"
        )),
    ))
}

/// Pins `record`'s base and applies the layers of `graft.toml` at it, from
/// the shared cache; a layer the cache does not have is built once, in a
/// throwaway reflink checkout.
pub(crate) fn apply_layers(
    ctx: &mut Ctx,
    record: &GraftRecord,
    from: Option<&str>,
) -> anyhow::Result<Vec<layers::Applied>> {
    let base = &record.base_commit;
    let commands = layers::Commands::new(&ctx.located.repo, base, &ctx.root_dir())?;
    let planned = layers::plan(
        &ctx.located.repo,
        &ctx.located.store,
        &ctx.layers,
        base,
        from,
        None,
        &record.overlays,
        &commands,
    )?;
    ctx.located.repo.pin(record.id, base, &record.name)?;
    if layers::needs_build(&planned, &ctx.layers) {
        let builder = ReflinkBackend::new(ctx.backend.mounts().join(".layer-build"));
        return grafts::build_in_scratch_tree(
            &mut ctx.located,
            &ctx.layers,
            &builder,
            &planned,
            &commands,
            &record.name,
            record.id,
            base,
            layers::BuildOutput::Quiet,
        );
    }
    layers::apply(
        &planned,
        &ctx.layers,
        &mut ctx.located.store,
        &ctx.backend.path(&record.name),
        &record.name,
        record.id,
        None,
        layers::BuildOutput::Quiet,
        &commands,
    )
}

/// Removes what a failed creation recorded.
fn release(ctx: &mut Ctx, record: &GraftRecord) {
    let _ = ctx.located.repo.unpin(record.id);
    let _ = ctx.located.store.delete_graft(record.id);
}

/// The lines `graft ref` prints on stderr: what it made, its layers and its
/// overlays.
pub(crate) fn report(ref_graft: &RefGraft, out: &mut Output) {
    let lead = if ref_graft.created { "created " } else { "" };
    out.notes.push(format!("{lead}{}", ref_graft.describe()));
    for layer in &ref_graft.layers {
        let how = if layer.built { "built" } else { "reused" };
        out.notes.push(format!(
            "  layer {}: {how} ({})",
            layer.path.display(),
            &layer.key.to_string()[..12]
        ));
    }
    if !ref_graft.record.overlays.is_empty() {
        out.notes.push(format!(
            "  overlaid read-only from Root: {}",
            shown(&ref_graft.record.overlays)
        ));
    }
}

/// `graft ref <rev>`: one line of stdout, the path, so `B="$(graft ref
/// origin/main)"` composes.
pub(crate) fn run(args: &RefArgs, env: &Environment) -> anyhow::Result<Output> {
    let mut out = Output::default();
    let ref_graft = ensure(env, &args.rev, &args.clone_ignored, &mut out)?;
    let path = ref_graft.path.display().to_string();
    out.stdout = format!("{path}\n");
    report(&ref_graft, &mut out);
    let record = ref_graft.record.clone();
    Ok(out.json_if(args.json, || {
        serde_json::json!({
            "ref": record.reference,
            "base": record.base_commit.as_str(),
            "name": record.name.as_str(),
            "path": ref_graft.path,
            "created": ref_graft.created,
            "backend": record.backend.to_string(),
            "read_only": true,
            "state": record.state.as_str(),
            "layers": ref_graft.layers.iter().map(|l| serde_json::json!({
                "path": l.path,
                "status": if l.built { "built" } else { "reused" },
                "key": l.key.to_string(),
            })).collect::<Vec<_>>(),
            "overlays": record.overlays,
        })
    }))
}
