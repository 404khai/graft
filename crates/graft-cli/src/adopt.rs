//! `graft adopt`: register an existing directory as a graft (ADR 0051).
//!
//! An agent's hand-made worktree, a checkout of Root made with git, or a
//! scratch copy of one can be adopted instead of re-created: the directory
//! stays where it is, and `graft status`, `diff`, `radar`, `rebase` and
//! `integrate` treat it like any other graft.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use graft_core::{CommitId, GraftName};
use graft_root::Repo;
use graft_root::graft::{GraftRepo, attach_worktree};

use crate::grafts::{Ctx, open, parse_name};
use crate::{Environment, Output};

/// Arguments for `graft adopt`.
#[derive(Debug, clap::Args)]
pub(crate) struct AdoptArgs {
    /// The directory to adopt: a checkout or copy of Root that already
    /// exists. It stays where it is; graft records it instead of creating
    /// a workspace.
    path: PathBuf,
    /// The graft's name: lowercase letters, digits and hyphens. Defaults to
    /// the directory's own name.
    #[arg(long, value_name = "NAME")]
    name: Option<String>,
    /// The commit the directory's files came from. Defaults to the commit
    /// it last shared history with Root (for a checkout), or Root's HEAD
    /// (for a directory with no git of its own).
    #[arg(long, value_name = "REF")]
    from: Option<String>,
    /// Check the directory and report what adopting it would do, without
    /// recording anything or writing a `.git` into it.
    #[arg(long)]
    dry_run: bool,
    /// Print JSON: `{name, path, base, branch, changed, attached_git}`.
    #[arg(long)]
    json: bool,
}

/// What adopting a directory would do.
struct Plan {
    /// The directory, canonical.
    path: PathBuf,
    name: GraftName,
    base: CommitId,
    /// Whether the directory needs a graft repository of its own.
    attach: bool,
}

/// `graft adopt`.
pub(crate) fn adopt(args: &AdoptArgs, env: &Environment) -> anyhow::Result<Output> {
    let mut ctx = open(env)
        .context("finding the Root to adopt into; run `graft adopt` in Root or pass --root PATH")?;
    let plan = plan(&ctx, args)?;
    if args.dry_run {
        return Ok(Output::stdout(format!(
            "Would adopt {} as graft {} (base {}){}\n",
            plan.path.display(),
            plan.name,
            plan.base.short(7),
            if plan.attach {
                ", writing a .git there and leaving its files alone"
            } else {
                ", using the checkout it already is"
            }
        ))
        .json_if(args.json, || {
            serde_json::json!({
                "name": plan.name.as_str(),
                "path": plan.path,
                "base": plan.base.as_str(),
                "branch": graft_root::graft::branch_name(&plan.name),
                "changed": serde_json::Value::Null,
                "attached_git": plan.attach,
                "dry_run": true,
            })
        }));
    }
    let branch = graft_root::graft::branch_name(&plan.name);
    if plan.attach {
        attach_worktree(&ctx.located.repo, &plan.path, &branch, &plan.base)
            .with_context(|| format!("attaching a graft repository to {}", plan.path.display()))?;
        // Record real stats for the files that match the base, so later
        // statuses hash only what differs.
        let _ = crate::integrate::git(&plan.path, &["update-index", "--refresh"]);
    }
    let record = match ctx
        .located
        .store
        .adopt_graft(&plan.name, &plan.base, &plan.path)
    {
        Ok(record) => record,
        Err(e) => {
            detach(&plan);
            return Err(e.into());
        }
    };
    if let Err(e) = ctx.located.repo.pin(record.id, &plan.base, &plan.name) {
        let _ = ctx.located.store.delete_graft(record.id);
        detach(&plan);
        return Err(e.into());
    }
    let (changed, deleted) = changed_paths(&plan)?;
    let mut out = Output::default();
    out.warnings
        .extend(claimed_elsewhere(&ctx, &plan, &changed));
    if plan.attach && !deleted.is_empty() {
        let shown: Vec<&str> = deleted.iter().take(3).map(String::as_str).collect();
        let one = deleted.len() == 1;
        out.warnings.push(format!(
            "{} {} in the base but {} not in the directory, so integrating it would delete {}: {}{}; pass --from with the commit its files came from if it is a partial copy",
            deleted.len(),
            if one { "file is" } else { "files are" },
            if one { "is" } else { "are" },
            if one { "it" } else { "them" },
            shown.join(", "),
            if deleted.len() > shown.len() {
                format!(" (and {} more)", deleted.len() - shown.len())
            } else {
                String::new()
            }
        ));
    }
    out.stdout = report(&plan, &changed);
    Ok(out.json_if(args.json, || {
        serde_json::json!({
            "name": plan.name.as_str(),
            "path": plan.path,
            "base": plan.base.as_str(),
            "branch": branch,
            "changed": changed,
            "attached_git": plan.attach,
        })
    }))
}

/// Removes the `.git` [`attach_worktree`] wrote, for an adoption that did
/// What `graft adopt` prints.
fn report(plan: &Plan, changed: &[String]) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "Adopted {} as graft {} (base {})\n",
        plan.path.display(),
        plan.name,
        plan.base.short(7)
    );
    if plan.attach {
        let _ = writeln!(
            text,
            "  wrote {}: a graft repository of the base; its files were not touched",
            plan.path.join(".git").display()
        );
    }
    if changed.is_empty() {
        text.push_str("  its files match the base; it has no changes yet\n");
        return text;
    }
    let shown: Vec<&str> = changed.iter().take(5).map(String::as_str).collect();
    let more = changed.len() - shown.len();
    let _ = writeln!(
        text,
        "  {} {} the base: {}{}",
        changed.len(),
        if changed.len() == 1 {
            "file differs from"
        } else {
            "files differ from"
        },
        shown.join(", "),
        if more > 0 {
            format!(" (and {more} more)")
        } else {
            String::new()
        }
    );
    let _ = writeln!(
        text,
        "  `graft status {}` lists them; `graft integrate {}` lands them",
        plan.name, plan.name
    );
    text
}

/// Removes the `.git` [`attach_worktree`] wrote, for an adoption that did
/// not complete.
fn detach(plan: &Plan) {
    if !plan.attach {
        return;
    }
    let git_dir = plan.path.join(".git");
    if let Err(e) = std::fs::remove_dir_all(&git_dir) {
        tracing::warn!(path = %git_dir.display(), error = %e, "could not remove an abandoned adoption's .git");
    }
}

/// The files that differ from the base, as sorted paths, and the ones the
/// directory does not have at all.
fn changed_paths(plan: &Plan) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let diffs = GraftRepo::open(&plan.path)?
        .changes_since(&plan.base)
        .with_context(|| format!("reading what {} changed", plan.path.display()))?;
    let mut paths: BTreeSet<String> = BTreeSet::new();
    let mut deleted: BTreeSet<String> = BTreeSet::new();
    for d in diffs {
        let path = d.path.display().to_string();
        if d.kind == graft_root::graft::ChangeKind::Deleted {
            deleted.insert(path.clone());
        }
        paths.insert(path);
    }
    Ok((paths.into_iter().collect(), deleted.into_iter().collect()))
}

/// Warnings for files the adopted graft changes that another live graft
/// claims: Radar will show the overlap, and neither side should be
/// surprised by it.
fn claimed_elsewhere(ctx: &Ctx, plan: &Plan, changed: &[String]) -> Vec<String> {
    let claims = match ctx.located.store.live_claims(None) {
        Ok(claims) => claims,
        Err(e) => return vec![format!("cannot read claims: {e}")],
    };
    let mut out = Vec::new();
    for claim in claims {
        if claim.graft == plan.name.as_str() {
            continue;
        }
        let covered = match claim.scope {
            graft_core::ClaimScope::File => changed.contains(&claim.path),
            graft_core::ClaimScope::Prefix => changed
                .iter()
                .any(|path| Path::new(path).starts_with(Path::new(&claim.path))),
        };
        if covered {
            out.push(match claim.scope {
                graft_core::ClaimScope::File => format!(
                    "graft {} claims {}; graft {} changes it too, so `graft radar` will show them overlapping",
                    claim.graft, claim.path, plan.name
                ),
                graft_core::ClaimScope::Prefix => format!(
                    "graft {} claims {}/; graft {} changes files under it too, so `graft radar` will show them overlapping",
                    claim.graft, claim.path, plan.name
                ),
            });
        }
    }
    out
}

/// Checks the directory and works out the base and name for adopting it.
fn plan(ctx: &Ctx, args: &AdoptArgs) -> anyhow::Result<Plan> {
    let path = args.path.canonicalize().map_err(|e| {
        crate::agent::coded(
            "not_found",
            format!("{}: {e}", args.path.display()),
            Some("pass the directory to adopt".to_owned()),
        )
    })?;
    if !path.is_dir() {
        bail!("{} is not a directory", path.display());
    }
    let root = &ctx.located.record.path;
    if path == *root {
        bail!(
            "{} is Root itself; `graft new <name>` creates a workspace next to it",
            path.display()
        );
    }
    if path.starts_with(root) {
        bail!(
            "{} is inside Root's working tree ({}); adopt a checkout of Root, not part of one",
            path.display(),
            root.display()
        );
    }
    if path.starts_with(ctx.home.roots_dir()) {
        bail!(
            "{} is inside $GRAFT_HOME, where graft keeps its own workspaces; `graft ls` shows them",
            path.display()
        );
    }
    let name = name_for(&path, args.name.as_deref())?;
    refuse_overlaps(ctx, &path)?;
    let (base, attach) = base_for(ctx, &path, args.from.as_deref())?;
    Ok(Plan {
        path,
        name,
        base,
        attach,
    })
}

/// The graft's name: `--name`, else the directory's own name, which must
/// already be a valid graft name.
fn name_for(path: &Path, given: Option<&str>) -> anyhow::Result<GraftName> {
    if let Some(given) = given {
        return parse_name(given);
    }
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    match raw.parse::<graft_core::GraftName>() {
        Ok(name) => Ok(name),
        Err(e) => {
            let hint = e.suggestion.as_ref().map_or_else(
                || "pass --name with lowercase letters, digits and hyphens".to_owned(),
                |slug| format!("pass --name \"{slug}\""),
            );
            Err(crate::agent::coded(
                "invalid_name",
                format!("{} is not a graft name ({e})", path.display()),
                Some(hint),
            ))
        }
    }
}

/// Refuses a directory that nests with another graft's: two grafts sharing
/// files would report and land each other's changes.
fn refuse_overlaps(ctx: &Ctx, path: &Path) -> anyhow::Result<()> {
    for other in ctx.located.store.grafts()? {
        if other.state == graft_core::GraftState::Pruned {
            continue;
        }
        let dir = ctx.dir(&other);
        if path.starts_with(&dir) || dir.starts_with(path) {
            bail!(
                "{} overlaps graft {} ({}); a graft's files must not nest inside another's",
                path.display(),
                other.name,
                dir.display()
            );
        }
    }
    Ok(())
}

/// The commit the directory's files are measured against, and whether it
/// needs a graft repository written into it.
fn base_for(ctx: &Ctx, path: &Path, from: Option<&str>) -> anyhow::Result<(CommitId, bool)> {
    let head = || -> anyhow::Result<CommitId> { Ok(ctx.located.repo.head_commit()?) };
    if path.join(".git").symlink_metadata().is_err() {
        // A plain copy: nothing inside says where its files came from, so
        // the base is Root's HEAD unless the caller names one.
        let base = match from {
            Some(rev) => ctx.located.repo.resolve_commit(rev)?,
            None => head()?,
        };
        if let Ok(parent) = Repo::discover(path)
            && parent.workdir() != path
        {
            bail!(
                "{} is inside the repository at {}; adopt a directory of its own, or the whole checkout",
                path.display(),
                parent.workdir().display()
            );
        }
        return Ok((base, true));
    }
    let repo = Repo::discover(path)
        .with_context(|| format!("opening the checkout at {}", path.display()))?;
    if repo.workdir() != path {
        bail!(
            "{} holds no checkout of its own; its .git belongs to {}",
            path.display(),
            repo.workdir().display()
        );
    }
    if !shares_objects(ctx, &repo)? {
        let how = if crate::agent::is_mcp() {
            format!(
                "graft_new, then graft_import with dir: \"{}\"",
                path.display()
            )
        } else {
            format!(
                "`graft new NAME`, then `graft import NAME --dir {}`",
                path.display()
            )
        };
        bail!(
            "{} is a different repository, not a checkout of Root, so graft cannot land its commits in Root; {how} brings its files into a graft",
            path.display()
        );
    }
    let base = match from {
        Some(rev) => ctx.located.repo.resolve_commit(rev)?,
        None => base_from_refs(path)?,
    };
    Ok((base, false))
}

/// The commit a checkout's changes are measured from: the newest commit its
/// HEAD shares with any ref but the branch it is on. A worktree of Root that
/// forked from `land` therefore measures against `land`'s tip, and one with
/// no changes of its own measures against its own HEAD.
fn base_from_refs(path: &Path) -> anyhow::Result<CommitId> {
    let own = crate::integrate::git(path, &["symbolic-ref", "-q", "HEAD"])
        .ok()
        .map(|s| s.trim().to_owned());
    let listed = crate::integrate::git(
        path,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )
    .unwrap_or_default();
    let mut best: Option<(usize, String, CommitId)> = None;
    for reference in listed.lines() {
        // The branch it is on says nothing about where its work started,
        // and graft's own refs are bookkeeping.
        if Some(reference.to_owned()) == own
            || reference.starts_with("refs/heads/graft-live/")
            || reference.starts_with("refs/graft/")
        {
            continue;
        }
        let Ok(merged) = crate::integrate::git(path, &["merge-base", "HEAD", reference]) else {
            continue;
        };
        let Some(distance) = crate::integrate::git(
            path,
            &["rev-list", "--count", &format!("{}..HEAD", merged.trim())],
        )
        .ok()
        .and_then(|c| c.trim().parse::<usize>().ok()) else {
            continue;
        };
        let Ok(commit) = merged.trim().parse::<CommitId>() else {
            continue;
        };
        let better = best
            .as_ref()
            .is_none_or(|(d, r, _)| distance < *d || (distance == *d && reference < r.as_str()));
        if better {
            best = Some((distance, reference.to_owned(), commit));
        }
    }
    if let Some((_, _, commit)) = best {
        return Ok(commit);
    }
    // No other ref shares its history: its own HEAD is the reference point,
    // so only uncommitted changes are its delta.
    crate::integrate::git(path, &["rev-parse", "HEAD"])?
        .trim()
        .parse()
        .with_context(|| format!("reading HEAD of {}", path.display()))
}

/// Whether `repo` reads Root's objects: it is a worktree of Root, or a
/// graft's own repository that alternates to Root's object store.
fn shares_objects(ctx: &Ctx, repo: &Repo) -> anyhow::Result<bool> {
    let root_common = ctx
        .located
        .repo
        .common_dir()
        .canonicalize()
        .context("resolving Root's git directory")?;
    let common = repo
        .common_dir()
        .canonicalize()
        .with_context(|| format!("resolving {}'s git directory", repo.workdir().display()))?;
    if common == root_common {
        return Ok(true);
    }
    let Ok(root_objects) = root_common.join("objects").canonicalize() else {
        return Ok(false);
    };
    let Ok(alternates) = std::fs::read_to_string(common.join("objects/info/alternates")) else {
        return Ok(false);
    };
    Ok(alternates.lines().any(|line| {
        Path::new(line.trim())
            .canonicalize()
            .is_ok_and(|p| p == root_objects)
    }))
}
