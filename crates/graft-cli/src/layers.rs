//! Layers on `graft new`, plus `graft trust` and `graft gc` (ADR 0004).
//!
//! A layer is built at most once per key: the first graft that needs it
//! runs its `build` command in the graft's working tree, the result moves
//! into the cache, and every graft (including the first) gets a reflinked
//! copy. Commands from `graft.toml` only run once approved with
//! `graft trust`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use graft_blueprint::{BLUEPRINT_FILE, LayerSpec, parse_layers};
use graft_core::{CommandHash, CommitId, GraftId, GraftName, LayerKey};
use graft_fs::{ReflinkCloner, clone_tree, human_bytes, unshared_bytes};
use graft_root::Repo;
use graft_root::layer::{CacheEntry, KeyInputs, LayerCache, command_hash, layer_key};
use graft_store::Store;

use crate::copy_warning::Gate;
use crate::timing::{time, time_layer};
use crate::{Environment, Output};

/// How the commands in `graft.toml` run: under the repository's shell,
/// with a scratch home of their own under the Root's `tmp/` (ADR 0055).
pub(crate) struct Commands {
    shell: crate::shell::Shell,
    scratch: PathBuf,
}

impl Commands {
    /// `[shell] program` of `graft.toml` at `base`, and `root_dir/tmp`
    /// for the scratch homes.
    pub(crate) fn new(repo: &Repo, base: &CommitId, root_dir: &Path) -> anyhow::Result<Self> {
        Ok(Self {
            shell: crate::shell::for_graft(repo, base)?,
            scratch: root_dir.join("tmp"),
        })
    }

    /// The shell an approved command runs under.
    pub(crate) fn shell(&self) -> &crate::shell::Shell {
        &self.shell
    }
}

/// Whether any planned layer still has to be built.
pub(crate) fn needs_build(planned: &[Planned], cache: &LayerCache) -> bool {
    planned.iter().any(|p| !cache.is_ready(&p.key))
}

/// A layer of the base commit's `graft.toml`, with its key worked out.
pub(crate) struct Planned {
    spec: LayerSpec,
    key: LayerKey,
}

/// What happened to one layer of a new graft.
pub(crate) struct Applied {
    pub path: PathBuf,
    pub key: LayerKey,
    pub built: bool,
}

/// Reads and parses `graft.toml` at `rev`. `None` if there is none.
fn layers_at(repo: &Repo, base: &CommitId) -> anyhow::Result<Option<Vec<LayerSpec>>> {
    let Some(text) = repo.read_file_at(base, Path::new(BLUEPRINT_FILE))? else {
        return Ok(None);
    };
    let text = String::from_utf8(text).context("graft.toml is not valid UTF-8")?;
    Ok(Some(parse_layers(&text, BLUEPRINT_FILE)?))
}

/// The text of `graft.toml` at `base` (empty if none).
fn text_at(repo: &Repo, base: &CommitId) -> anyhow::Result<String> {
    Ok(repo
        .read_file_at(base, Path::new(BLUEPRINT_FILE))?
        .map(String::from_utf8)
        .transpose()
        .context("graft.toml is not valid UTF-8")?
        .unwrap_or_default())
}

fn describe(spec: &LayerSpec, shell: &crate::shell::Shell) -> String {
    let mut s = format!("{}: build `{}`", spec.path.display(), spec.build);
    if let Some(t) = &spec.toolchain {
        let _ = write!(s, ", toolchain `{t}`");
    }
    s.push_str(&shell.note());
    s
}

fn hash_of(spec: &LayerSpec, shell: &crate::shell::Shell) -> CommandHash {
    command_hash(
        &spec.path,
        &spec.build,
        spec.toolchain.as_deref(),
        shell.configured(),
    )
}

/// `command` in Root's top level, under the repository's shell and with a
/// scratch home of its own (ADR 0055).
fn run_toolchain(
    repo: &Repo,
    command: &str,
    shell: &crate::shell::Shell,
    scratch: &Path,
) -> anyhow::Result<Vec<u8>> {
    let home = crate::run::ScratchHome::create(scratch)?;
    let out = Command::new(shell.program())
        .args(["-c", command])
        .current_dir(repo.workdir())
        .envs(home.env())
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running toolchain command `{command}`"))?;
    if !out.status.success() {
        bail!("toolchain command `{command}` failed ({})", out.status);
    }
    Ok(out.stdout)
}

/// Works out each layer's key for a graft of `base`, refusing before
/// anything is created if a command would have to run without approval.
/// A path explicitly cloned from Root replaces a layer at the same path.
#[allow(clippy::too_many_arguments)] // the graft's base and its filters, from two call sites
pub(crate) fn plan(
    repo: &Repo,
    store: &Store,
    cache: &LayerCache,
    base: &CommitId,
    from: Option<&str>,
    only: Option<&[PathBuf]>,
    cloned: &[PathBuf],
    commands: &Commands,
) -> anyhow::Result<Vec<Planned>> {
    let shell = commands.shell();
    let Some(mut specs) = layers_at(repo, base)? else {
        return Ok(Vec::new());
    };
    if let Some(only) = only {
        specs.retain(|s| only.contains(&s.path));
    }
    specs.retain(|s| !cloned.contains(&s.path));
    for spec in &specs {
        if let Some(path) = cloned
            .iter()
            .find(|p| p.starts_with(&spec.path) || spec.path.starts_with(p))
        {
            bail!(
                "--clone-ignored {}: overlaps layer {}; use the exact layer path or omit the overlap",
                path.display(),
                spec.path.display(),
            );
        }
    }
    // Approval is checked first, so an untrusted toolchain command never runs.
    let trusted = |spec: &LayerSpec| store.is_trusted(&hash_of(spec, shell));
    let mut untrusted = Vec::new();
    for spec in &specs {
        if repo.tree_has(base, &spec.path)? {
            bail!(
                "layer {} is tracked in git at {}; layers must be untracked (add it to .gitignore and `git rm -r --cached` it)",
                spec.path.display(),
                base.short(7)
            );
        }
        if spec.toolchain.is_some() && !trusted(spec)? {
            untrusted.push(spec);
        }
    }

    let mut planned = Vec::with_capacity(specs.len());
    for spec in &specs {
        if untrusted.iter().any(|u| u.path == spec.path) {
            continue;
        }
        let mut files = Vec::with_capacity(spec.inputs.len());
        for input in &spec.inputs {
            let contents = repo.read_file_at(base, input)?.with_context(|| {
                format!(
                    "layer {}: input {} does not exist at {}",
                    spec.path.display(),
                    input.display(),
                    base.short(7)
                )
            })?;
            files.push((input.clone(), contents));
        }
        let toolchain_output = match &spec.toolchain {
            Some(t) => run_toolchain(repo, t, shell, &commands.scratch)?,
            None => Vec::new(),
        };
        let key = layer_key(&KeyInputs {
            path: &spec.path,
            build: &spec.build,
            toolchain: spec.toolchain.as_deref(),
            toolchain_output: &toolchain_output,
            files: &files,
        });
        if !cache.is_ready(&key) && !trusted(spec)? {
            untrusted.push(spec);
            continue;
        }
        planned.push(Planned {
            spec: spec.clone(),
            key,
        });
    }

    if !untrusted.is_empty() {
        let mut msg = String::from(
            "graft.toml declares layer commands that have not been approved, so nothing was created:\n",
        );
        for spec in untrusted {
            let _ = writeln!(msg, "  {}", describe(spec, shell));
        }
        let trust = match from {
            Some(rev) => format!("graft trust --from {rev}"),
            None => "graft trust".to_owned(),
        };
        let _ = write!(
            msg,
            "Review them, approve with `{trust}`, then rerun graft new."
        );
        bail!(msg);
    }
    Ok(planned)
}

/// How much of a layer build's output reaches the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildOutput {
    /// A one-line notice; the output goes to the layer's build log
    /// (`layers/<key>.log`) and its tail is shown only if the build fails.
    Quiet,
    /// The build's output as it runs (`graft new --verbose`).
    Stream,
}

/// Which program a build command starts and the `PATH` it ran with, for
/// a failed build: under `graft mcp` the environment is the MCP client's,
/// not the user's shell (ADR 0025).
fn build_environment(command: &str) -> String {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = command.split_whitespace().next().unwrap_or("");
    let found = if program.contains('/') || program.is_empty() {
        None
    } else {
        std::env::split_paths(&path)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    };
    let program = match found {
        Some(p) => format!("`{program}` is {}", p.display()),
        None if program.contains('/') => format!("`{program}`"),
        None => format!("`{program}` is not on PATH"),
    };
    format!(
        "build environment: {program}; PATH={}",
        path.to_string_lossy()
    )
}

/// The last bytes of a failed build's output that are shown.
const FAILED_TAIL: usize = 8000;

#[allow(clippy::too_many_arguments)] // the layer, the graft and how to run it
fn build(
    spec: &LayerSpec,
    key: &LayerKey,
    cache: &LayerCache,
    graft_dir: &Path,
    name: &GraftName,
    id: GraftId,
    output: BuildOutput,
    shell: &crate::shell::Shell,
    scratch: &Path,
) -> anyhow::Result<()> {
    let target = graft_dir.join(&spec.path);
    if std::fs::symlink_metadata(&target).is_ok() {
        bail!(
            "layer {}: {} already exists before its build ran",
            spec.path.display(),
            target.display()
        );
    }
    // A home and temp directory of its own, outside the graft: a build
    // that writes a cache, a log or `user://` data under `$HOME` or
    // `$TMPDIR` works without polluting or racing on the operator's home
    // (ADR 0055). The operator's home stays reachable read-only through
    // `GRAFT_SANDBOX_REAL_HOME`.
    let home = crate::run::ScratchHome::create(scratch)?;
    let mut cmd = Command::new(shell.program());
    cmd.args(["-c", &spec.build])
        .current_dir(graft_dir)
        .envs(home.env())
        .env("GRAFT_NAME", name.as_str())
        .env("GRAFT_ID", id.to_string())
        .env("GRAFT_LAYER", &spec.path)
        .stdin(Stdio::null());
    let log_path = cache.log_path(key);
    let running = || format!("layer {}: running `{}`", spec.path.display(), spec.build);
    let (status, log) = match output {
        BuildOutput::Stream => {
            // Build output is progress, not graft's result: keep stdout clean.
            cmd.stdout(Stdio::from(std::io::stderr()))
                .stderr(Stdio::inherit());
            (cmd.status().with_context(running)?, None)
        }
        BuildOutput::Quiet => {
            // Shown now, before the wait, not with graft new's result.
            let _ = writeln!(
                std::io::stderr(),
                "Building layer {} (`{}`); its output goes to {}",
                spec.path.display(),
                spec.build,
                log_path.display()
            );
            // One file for both streams keeps their interleaving.
            let mut log = cache.create_log(key)?;
            cmd.stdout(log.try_clone()?).stderr(log.try_clone()?);
            let status = cmd.status().with_context(running)?;
            let mut text = Vec::new();
            std::io::Seek::rewind(&mut log)?;
            std::io::Read::read_to_end(&mut log, &mut text)?;
            (status, Some(text))
        }
    };
    if !status.success() {
        // A failed build leaves nothing behind; its output is in the error.
        let _ = std::fs::remove_file(&log_path);
        let hint = crate::shell::syntax_hint(
            shell,
            "build",
            "[shell] program",
            &String::from_utf8_lossy(log.as_deref().unwrap_or_default()),
        );
        let shown = log.map_or_else(String::new, |text| {
            let tail = String::from_utf8_lossy(&text[text.len().saturating_sub(FAILED_TAIL)..])
                .into_owned();
            format!(
                " (rerun with --verbose for its full output):\n{}",
                tail.trim_end()
            )
        });
        let retry = crate::agent::suggest("rerun `graft new`", "call graft_new again");
        let env_line = build_environment(&spec.build);
        return Err(crate::agent::coded(
            "layer_build_failed",
            format!(
                "layer {}: build `{}` failed ({status}) under `{}`{shown}{hint}\n{env_line}",
                spec.path.display(),
                spec.build,
                shell.program().display()
            ),
            Some(format!(
                "nothing was created; fix the build command or its toolchain \
                 ([[layer]] in graft.toml), then {retry}"
            )),
        ));
    }
    match std::fs::symlink_metadata(&target) {
        Ok(m) if m.is_dir() => Ok(()),
        _ => {
            let _ = std::fs::remove_file(&log_path);
            bail!(
                "layer {}: build `{}` succeeded but did not create the directory {}",
                spec.path.display(),
                spec.build,
                spec.path.display()
            )
        }
    }
}

/// Builds missing layers and, if `materialize` (the gate that decides
/// whether a copied layer is warned about), reflinks every layer into the
/// new graft, recording its references. Virtual grafts pass
/// `materialize = None`: graftd serves layers from the cache, and
/// `graft_dir` is only used to build missing layers. Holds each layer's lock from the readiness
/// check until its reference is recorded, so `graft gc` cannot remove it in
/// between.
#[allow(clippy::too_many_arguments)] // the graft's identity and two modes, from three call sites
pub(crate) fn apply(
    planned: &[Planned],
    cache: &LayerCache,
    store: &mut Store,
    graft_dir: &Path,
    name: &GraftName,
    id: GraftId,
    materialize: Option<&Gate>,
    output: BuildOutput,
    commands: &Commands,
) -> anyhow::Result<Vec<Applied>> {
    let mut applied = Vec::with_capacity(planned.len());
    for p in planned {
        let layer = p.spec.path.as_path();
        let lock = time_layer("lock layer", layer, || cache.lock(&p.key))?;
        let mut built = false;
        if !cache.is_ready(&p.key) {
            time_layer("build layer", layer, || {
                build(
                    &p.spec,
                    &p.key,
                    cache,
                    graft_dir,
                    name,
                    id,
                    output,
                    commands.shell(),
                    &commands.scratch,
                )
            })?;
            time_layer("install layer", layer, || {
                cache.install(&p.key, &graft_dir.join(&p.spec.path), &lock)
            })?;
            built = true;
        }
        time_layer("record layer", layer, || -> anyhow::Result<()> {
            store.record_layer(&p.key, &p.spec.path, &p.spec.build)?;
            store.add_layer_ref(id, &p.key)?;
            Ok(())
        })?;
        let Some(gate) = materialize else {
            drop(lock);
            applied.push(Applied {
                path: p.spec.path.clone(),
                key: p.key,
                built,
            });
            continue;
        };
        let cloner = match graft_fs::same_filesystem(cache.dir(), graft_dir) {
            Ok(true) => ReflinkCloner::new(),
            _ => ReflinkCloner::copy_only(
                "the layer cache and the graft are on different filesystems",
            ),
        };
        let what = format!("layer {}", p.spec.path.display());
        let cloner = cloner.notify(gate.notifier(Some(what)));
        let target = graft_dir.join(&p.spec.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        time_layer("clone layer", layer, || {
            clone_tree(&cache.path(&p.key), &target, &cloner)
        })
        .with_context(|| format!("layer {}: copying it into the graft", p.spec.path.display()))?;
        drop(lock);
        applied.push(Applied {
            path: p.spec.path.clone(),
            key: p.key,
            built,
        });
    }
    if materialize.is_some() {
        let paths: Vec<&Path> = planned.iter().map(|p| p.spec.path.as_path()).collect();
        time("exclude layers", || {
            graft_root::graft::exclude_paths(graft_dir, &paths)
        })?;
    }
    Ok(applied)
}

/// Clones every planned layer that is already in the cache into `dir`
/// (a scratch checkout, not a graft: no references are recorded and
/// nothing is built). Returns the layers that were missing.
pub(crate) fn link_ready(
    planned: &[Planned],
    cache: &LayerCache,
    dir: &Path,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut missing = Vec::new();
    for p in planned {
        if !cache.is_ready(&p.key) {
            missing.push(p.spec.path.clone());
            continue;
        }
        let lock = cache.lock(&p.key)?;
        let cloner = match graft_fs::same_filesystem(cache.dir(), dir) {
            Ok(true) => ReflinkCloner::new(),
            _ => ReflinkCloner::copy_only("different filesystems"),
        };
        let target = dir.join(&p.spec.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        clone_tree(&cache.path(&p.key), &target, &cloner)
            .with_context(|| format!("layer {}: copying it", p.spec.path.display()))?;
        drop(lock);
    }
    Ok(missing)
}

/// Arguments for `graft trust`.
#[derive(Debug, clap::Args)]
pub(crate) struct TrustArgs {
    /// Revision whose graft.toml to approve. Defaults to Root's HEAD.
    #[arg(long, value_name = "REF")]
    from: Option<String>,
    /// Print JSON: `{ref, base, approved: [...], already_approved:
    /// [...], note}`.
    #[arg(long)]
    json: bool,
}

/// Approves the layer commands and sandbox write paths in `graft.toml`.
#[allow(clippy::too_many_lines)] // one approval loop per kind of command, with its JSON
pub(crate) fn trust(args: &TrustArgs, env: &Environment) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let mut located = graft_store::registry::locate(home, env.start())?;
    crate::schema_note::migrated(&located.store);
    let rev = args.from.as_deref().unwrap_or("HEAD");
    let base = located.repo.resolve_commit(rev)?;
    let Some(specs) = layers_at(&located.repo, &base)? else {
        let note = format!(
            "No {BLUEPRINT_FILE} at {rev} ({}); nothing to approve.",
            base.short(7)
        );
        let mut out = Output::stdout(format!("{note}\n"));
        if args.json {
            out.json = Some(serde_json::json!({
                "ref": rev,
                "base": base.as_str(),
                "approved": [],
                "already_approved": [],
                "note": note,
            }));
        }
        return Ok(out);
    };
    let sandbox = crate::run::sandbox_at(&located.repo, &base)?;
    let has_blueprints = !crate::blueprints::blueprints_at(&located.repo, &base)?.is_empty();
    let has_radar = graft_blueprint::parse_radar(&text_at(&located.repo, &base)?, BLUEPRINT_FILE)?
        .test
        .is_some();
    let has_integrate = !crate::integrate::approvals_at(&located.repo, &base)?.is_empty();
    if specs.is_empty()
        && sandbox.write.is_empty()
        && !has_blueprints
        && !has_radar
        && !has_integrate
    {
        let note = format!("{BLUEPRINT_FILE} at {rev} declares nothing to approve.");
        let mut out = Output::stdout(format!("{note}\n"));
        if args.json {
            out.json = Some(serde_json::json!({
                "ref": rev,
                "base": base.as_str(),
                "approved": [],
                "already_approved": [],
                "note": note,
            }));
        }
        return Ok(out);
    }
    let shell = crate::shell::for_graft(&located.repo, &base)?;
    let mut out = String::new();
    let mut approved = Vec::new();
    let mut already = Vec::new();
    let approve = |store: &mut graft_store::Store,
                   hash: CommandHash,
                   what: String,
                   out: &mut String,
                   approved: &mut Vec<String>,
                   already: &mut Vec<String>|
     -> anyhow::Result<()> {
        if store.is_trusted(&hash)? {
            let _ = writeln!(out, "Already approved {what}");
            already.push(what);
        } else {
            store.trust(&hash, &what)?;
            let _ = writeln!(out, "Approved {what}");
            approved.push(what);
        }
        Ok(())
    };
    for spec in crate::blueprints::blueprints_at(&located.repo, &base)?.values() {
        for (hash, what) in crate::blueprints::approvals(spec, &shell) {
            approve(
                &mut located.store,
                hash,
                what,
                &mut out,
                &mut approved,
                &mut already,
            )?;
        }
    }
    for (hash, what) in crate::integrate::approvals_at(&located.repo, &base)? {
        approve(
            &mut located.store,
            hash,
            what,
            &mut out,
            &mut approved,
            &mut already,
        )?;
    }
    if let Some(test) =
        graft_blueprint::parse_radar(&text_at(&located.repo, &base)?, BLUEPRINT_FILE)?.test
    {
        let hash = crate::radar::approval_hash(&test);
        let what = format!("radar test `{test}`");
        approve(
            &mut located.store,
            hash,
            what,
            &mut out,
            &mut approved,
            &mut already,
        )?;
    }
    for path in &sandbox.write {
        let hash = graft_root::layer::sandbox_write_hash(path);
        let what = format!("sandbox write {path}");
        approve(
            &mut located.store,
            hash,
            what,
            &mut out,
            &mut approved,
            &mut already,
        )?;
    }
    for spec in &specs {
        let hash = hash_of(spec, &shell);
        let what = describe(spec, &shell);
        approve(
            &mut located.store,
            hash,
            what,
            &mut out,
            &mut approved,
            &mut already,
        )?;
    }
    let mut output = Output::stdout(out);
    if args.json {
        output.json = Some(serde_json::json!({
            "ref": rev,
            "base": base.as_str(),
            "approved": approved,
            "already_approved": already,
            "note": serde_json::Value::Null,
        }));
    }
    Ok(output)
}

/// Arguments for `graft gc`.
#[derive(Debug, clap::Args)]
pub(crate) struct GcArgs {
    /// Report what would be removed without removing it.
    #[arg(long)]
    dry_run: bool,
    /// Print JSON: `{dry_run, removed_layers, freed_bytes, kept, busy,
    /// blobs_removed, blobs_freed_bytes, trash_removed}`.
    #[arg(long)]
    json: bool,
}

/// Removes layers no graft references, and leftovers of interrupted builds.
pub(crate) fn gc(args: &GcArgs, env: &Environment) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let mut located = graft_store::registry::locate(home, env.start())?;
    crate::schema_note::migrated(&located.store);
    let cache = LayerCache::new(home.root_dir(&located.record.id).join("layers"));
    let store = &mut located.store;

    let (mut removed, mut freed, mut kept, mut busy) = (0u64, 0u64, 0u64, 0u64);
    for entry in cache.entries()? {
        let key = match &entry {
            CacheEntry::Ready(k) | CacheEntry::Temp { key: k, .. } => *k,
        };
        // A held lock means a graft new is building or adopting this layer.
        let Some(lock) = cache.try_lock(&key)? else {
            busy += 1;
            continue;
        };
        if matches!(entry, CacheEntry::Ready(_)) && store.layer_ref_count(&key)? > 0 {
            kept += 1;
            continue;
        }
        let path = match &entry {
            CacheEntry::Ready(k) => cache.path(k),
            CacheEntry::Temp { path, .. } => path.clone(),
        };
        freed += unshared_bytes(&path).unwrap_or(0);
        removed += 1;
        if !args.dry_run {
            cache.remove(&entry, &lock)?;
            if matches!(entry, CacheEntry::Ready(_)) {
                store.delete_layer(&key)?;
            }
        }
    }
    // Records whose directory is already gone.
    if !args.dry_run {
        for layer in store.layers()? {
            if layer.refs == 0 && !cache.is_ready(&layer.key) {
                store.delete_layer(&layer.key)?;
            }
        }
    }

    let blobs = if args.dry_run {
        None
    } else {
        Some(sweep_blobs(home, &located)?)
    };
    // Working trees a background prune did not get to finish.
    let trash = if args.dry_run {
        0
    } else {
        crate::grafts::sweep_trash(&crate::grafts::open(env)?, true)?
    };

    let verb = if args.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    let mut out = format!("{verb} {removed} layer(s), freeing {}.", human_bytes(freed));
    let _ = write!(out, " Kept {kept} in use");
    if busy > 0 {
        let _ = write!(out, "; skipped {busy} being built");
    }
    out.push_str(".\n");
    if let Some((count, bytes)) = blobs.filter(|(count, _)| *count > 0) {
        let _ = writeln!(
            out,
            "Removed {count} unreferenced blob(s), freeing {}.",
            human_bytes(bytes)
        );
    }
    if trash > 0 {
        let _ = writeln!(out, "Removed {trash} pruned working tree(s).");
    }
    let mut output = Output::stdout(out);
    if args.json {
        output.json = Some(serde_json::json!({
            "dry_run": args.dry_run,
            "removed_layers": removed,
            "freed_bytes": freed,
            "kept": kept,
            "busy": busy,
            "blobs_removed": blobs.map(|(count, _)| count),
            "blobs_freed_bytes": blobs.map(|(_, bytes)| bytes),
            "trash_removed": trash,
        }));
    }
    Ok(output)
}

/// Deletes delta blobs no graft references. graftd does it under every
/// graft's write lock; without a daemon, holding its lock keeps one from
/// starting (and storing blobs) meanwhile.
fn sweep_blobs(
    home: &graft_core::GraftHome,
    located: &graft_store::registry::Located,
) -> anyhow::Result<(u64, u64)> {
    let root = located.record.id;
    if let Ok(mut client) = graft_daemon::Client::connect(home) {
        let swept = client.gc(&root)?;
        return Ok((swept.blobs, swept.bytes));
    }
    let lock_path = graft_daemon::paths::lock_file(home);
    let Ok(lock) = std::fs::OpenOptions::new()
        .write(true)
        .create(false)
        .open(&lock_path)
    else {
        // graftd never ran here, so there are no virtual grafts or blobs.
        return Ok((0, 0));
    };
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            anyhow::bail!("graftd is starting; rerun `graft gc` in a moment")
        }
        Err(std::fs::TryLockError::Error(e)) => {
            return Err(e).with_context(|| format!("locking {}", lock_path.display()));
        }
    }
    let keep = located.store.referenced_blobs()?;
    let blobs = graft_store::blobs::BlobStore::new(home.root_dir(&root).join("blobs"));
    Ok(blobs.sweep(&keep)?)
}
