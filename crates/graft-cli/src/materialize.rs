//! `graft materialize` and `graft import` (ADRs 0020, 0042).
//!
//! Materialize writes a graft's files (its base with its changes; not
//! layers or ignored files) out as a plain directory or a branch in Root
//! (committed as asked, and pushed for a pull request), for tools that cannot work on a graft directly. Import is the way back:
//! it makes a graft's files match a directory or branch, so the graft's
//! delta becomes the difference between that tree and the graft's base.
//!
//! A branch is written the way git would write it from a checkout of the
//! base with the changes over it, without the checkout: the base tree is in
//! Root's object store already, so only the changed blobs and the trees on
//! their paths are written, and the branch moves with one compare-and-swap
//! ref update at the end. A failure before that leaves objects git will
//! collect, and no branch.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use graft_core::{CommitId, GraftId, GraftName, GraftState};
use graft_fs::{FsBackend, GraftSpec, ReflinkBackend};
use graft_root::graft::{ChangeKind, FileDiff};

use crate::grafts::{Ctx, daemon, find, open, parse_name};
use crate::integrate::{changes, git, graft_is_link, graft_mode, read_entry, write_entry};
use crate::{Environment, Output};

/// Arguments for `graft materialize`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent clap flags
pub(crate) struct MaterializeArgs {
    /// The graft.
    name: String,
    /// Create this branch in Root, one commit on the graft's base (or on
    /// `--parent`); with `--append`, add a commit to it.
    #[arg(long, value_name = "BRANCH", required_unless_present = "dir")]
    branch: Option<String>,
    /// Write the files to this directory, which must not exist or be empty.
    #[arg(long, value_name = "PATH")]
    dir: Option<PathBuf>,
    /// The commit message; each one is a paragraph, as with `git commit
    /// -m`. Default: `chore: materialize graft <name>`.
    #[arg(short = 'm', long, value_name = "MSG", requires = "branch")]
    message: Vec<String>,
    /// Read the commit message from this file (`-` for stdin).
    #[arg(
        short = 'F',
        long,
        value_name = "FILE",
        requires = "branch",
        conflicts_with = "message"
    )]
    message_file: Option<PathBuf>,
    /// Add a trailer to the message, e.g. `Co-Authored-By: A <a@b.c>`.
    /// Repeatable.
    #[arg(long, value_name = "TOKEN: VALUE", requires = "branch")]
    trailer: Vec<String>,
    /// Leave out the `Graft: <name> <id>` trailer.
    #[arg(long, requires = "branch")]
    no_graft_trailer: bool,
    /// The commit's author, as `Name <email>` (default: from git config).
    #[arg(long, value_name = "AUTHOR", requires = "branch")]
    author: Option<String>,
    /// Commit onto this branch or commit of Root instead of the graft's
    /// base. The commit's files are still the graft's.
    #[arg(
        long,
        value_name = "REV",
        requires = "branch",
        conflicts_with = "append"
    )]
    parent: Option<String>,
    /// Add a commit to the branch if it exists (as made by an earlier
    /// materialize of this graft): its files are the graft's, its parent
    /// the branch's tip. Nothing is committed if the branch has them
    /// already. Creates the branch if it does not exist.
    #[arg(long, requires = "branch")]
    append: bool,
    /// Then push the branch to this remote of Root (default `origin`).
    #[arg(
        long,
        value_name = "REMOTE",
        num_args = 0..=1,
        default_missing_value = "origin",
        requires = "branch"
    )]
    push: Option<String>,
}

/// Arguments for `graft import`.
#[derive(Debug, clap::Args)]
pub(crate) struct ImportArgs {
    /// The graft whose files to replace.
    name: String,
    /// Take the files from this directory (its `.git` is ignored).
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with = "branch",
        required_unless_present = "branch"
    )]
    dir: Option<PathBuf>,
    /// Take the files from this branch or commit of Root.
    #[arg(long, value_name = "REV")]
    branch: Option<String>,
}

/// A scratch checkout of `commit` under `$GRAFT_HOME`, removed on drop.
struct Scratch {
    backend: ReflinkBackend,
    name: GraftName,
    id: GraftId,
    path: PathBuf,
}

impl Scratch {
    fn new(ctx: &Ctx, commit: &CommitId) -> anyhow::Result<Self> {
        let backend = ReflinkBackend::new(ctx.root_dir().join("integrate"));
        let id = GraftId::random()?;
        let name: GraftName = format!("export-{}", &id.to_string()[..12]).parse()?;
        let created = backend.create(
            &ctx.located.repo,
            &GraftSpec {
                id,
                name: &name,
                base: commit,
                read_only: false,
            },
        )?;
        Ok(Self {
            backend,
            name,
            id,
            path: created.path,
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = self.backend.prune(&self.name, self.id) {
            tracing::warn!(error = %e, "could not remove a scratch checkout");
        }
    }
}

/// Applies a graft's changes to a checkout of its base.
fn apply_changes(
    ctx: &Ctx,
    record: &graft_store::GraftRecord,
    dir: &Path,
    diffs: &[FileDiff],
) -> anyhow::Result<()> {
    for d in diffs {
        let target = dir.join(&d.change.path);
        let link = graft_is_link(ctx, record, &d.change.path);
        write_entry(&target, d.new.as_deref(), link)?;
        if !link
            && d.new.is_some()
            && let Some(mode) = graft_mode(ctx, record, &d.change.path)
        {
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// `graft materialize`.
pub(crate) fn materialize(args: &MaterializeArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let ctx = open(env)?;
    let record = find(&ctx.located.store, &name)?;
    crate::grafts::ensure_writable(&record, "be written out")?;
    if let Some(dir) = &args.dir
        && dir.exists()
        && std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_some())
    {
        bail!(
            "{} exists and is not an empty directory; materialize never overwrites",
            dir.display()
        );
    }
    let tip = match &args.branch {
        Some(b) => existing_branch(&ctx, b)?,
        None => None,
    };
    if let (Some(b), Some(t)) = (&args.branch, &tip)
        && !args.append
    {
        // --parent may build on the branch (or a commit after its tip),
        // never drop its commits.
        let builds_on = args.parent.as_deref().is_some_and(|rev| {
            ctx.located.repo.resolve_commit(rev).is_ok_and(|p| {
                git(
                    &ctx.located.record.path,
                    &["merge-base", "--is-ancestor", t.as_str(), p.as_str()],
                )
                .is_ok()
            })
        });
        if !builds_on {
            bail!(
                "branch {b} already exists in Root; choose another name, pass --append to add a commit to it, or --parent {b} to build on it as it is"
            );
        }
    }
    if let Some(remote) = &args.push
        && remote.starts_with('-')
    {
        bail!("--push takes a remote name, not {remote}");
    }
    let mut out = Output::default();
    let diffs = crate::timing::time("materialize:changes", || changes(&ctx, &record, &mut out))?;
    if let Some(b) = &args.branch {
        commit_branch(&ctx, &record, args, b, tip.as_ref(), &diffs, &mut out)?;
    }
    if let Some(dir) = &args.dir {
        // The files are wanted on disk too: a checkout of the base with the
        // changes written over it.
        let scratch = Scratch::new(&ctx, &record.base_commit)?;
        apply_changes(&ctx, &record, &scratch.path, &diffs)?;
        // An empty directory may be there already; rmdir cannot remove
        // anything else.
        if dir.exists() {
            std::fs::remove_dir(dir)
                .with_context(|| format!("replacing empty {}", dir.display()))?;
        }
        let parent = dir
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
        let cloner = match graft_fs::same_filesystem(&scratch.path, parent) {
            Ok(true) => graft_fs::ReflinkCloner::new(),
            _ => graft_fs::ReflinkCloner::copy_only("different filesystems"),
        };
        graft_fs::clone_tree(&scratch.path, dir, &cloner)
            .with_context(|| format!("writing {}", dir.display()))?;
        let copied_git = dir.join(".git");
        std::fs::remove_dir_all(&copied_git)
            .with_context(|| format!("removing {}", copied_git.display()))?;
        let _ = writeln!(
            out.stdout,
            "Materialized graft {name} into {}",
            dir.display()
        );
    }
    Ok(out)
}

/// The commit `refs/heads/<branch>` of Root points at, if it exists.
fn existing_branch(ctx: &Ctx, branch: &str) -> anyhow::Result<Option<CommitId>> {
    if branch.starts_with('-') {
        bail!("{branch} is not a branch name");
    }
    Ok(ctx
        .located
        .repo
        .resolve_commit(&format!("refs/heads/{branch}"))
        .ok())
}

/// The commit message `args` ask for, without trailers.
fn message(args: &MaterializeArgs, name: &GraftName) -> anyhow::Result<String> {
    let text = if let Some(file) = &args.message_file {
        if file.as_os_str() == "-" {
            std::io::read_to_string(std::io::stdin()).context("reading the message from stdin")?
        } else {
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?
        }
    } else if args.message.is_empty() {
        format!("chore: materialize graft {name}")
    } else {
        args.message.join("\n\n")
    };
    if text.trim().is_empty() {
        bail!("the commit message is empty");
    }
    Ok(text)
}

/// Paths where `branch_tip` has changes that committing `tree` on it would
/// undo: what the branch changed since the graft last put its files there
/// (its newest commit with the graft's trailer, else the graft's base),
/// merged with `tree`, must give `tree` back. `root` has both commits and
/// the tree.
fn undone_paths(
    root: &Path,
    record: &graft_store::GraftRecord,
    branch_tip: &CommitId,
    tree: &str,
) -> anyhow::Result<Vec<String>> {
    let range = format!("{}..{}", record.base_commit.as_str(), branch_tip.as_str());
    let grep = format!("--grep=Graft: {} {}", record.name, record.id);
    let last = git(
        root,
        &["log", "-1", "--format=%H", "--fixed-strings", &grep, &range],
    )?;
    let since = if last.is_empty() {
        record.base_commit.as_str().to_owned()
    } else {
        last
    };
    let candidate = git(
        root,
        &[
            "commit-tree",
            tree,
            "-p",
            branch_tip.as_str(),
            "-m",
            "candidate",
        ],
    )?;
    let merged = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-tree", "--write-tree", "--name-only", "--no-messages"])
        .arg(format!("--merge-base={since}"))
        .args([candidate.as_str(), branch_tip.as_str()])
        .output()
        .context("running git merge-tree")?;
    let stdout = String::from_utf8_lossy(&merged.stdout);
    let mut lines = stdout.lines();
    let merged_tree = lines.next().unwrap_or_default();
    let paths = match merged.status.code() {
        Some(0) if merged_tree == tree => return Ok(Vec::new()),
        Some(0) => git(
            root,
            &["diff", "--name-only", "--no-renames", tree, merged_tree],
        )?,
        // Conflicts: the paths follow the tree.
        Some(1) => {
            let conflicted = lines.collect::<Vec<_>>().join("\n");
            if conflicted.trim().is_empty() {
                "conflicting changes".to_owned()
            } else {
                conflicted
            }
        }
        _ => bail!(
            "git merge-tree failed (Git 2.40 or later is needed for --append): {}",
            String::from_utf8_lossy(&merged.stderr).trim()
        ),
    };
    Ok(paths
        .lines()
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// `tip`, the parent for `--append` to branch `branch`, once it is safe:
/// the branch holds the graft's base and nothing the graft would undo.
fn append_onto(
    record: &graft_store::GraftRecord,
    branch: &str,
    tip: &CommitId,
    root: &Path,
    tree: &str,
) -> anyhow::Result<CommitId> {
    let name = &record.name;
    let base = record.base_commit.as_str();
    if git(root, &["merge-base", "--is-ancestor", base, tip.as_str()]).is_err() {
        bail!(
            "branch {branch} does not contain graft {name}'s base {} (was the graft rebased since?); materialize to a new branch, or pass --parent to choose the commit to build on",
            record.base_commit.short(12)
        );
    }
    let undone = undone_paths(root, record, tip, tree)?;
    if !undone.is_empty() {
        let shown: Vec<_> = undone.iter().take(5).map(String::as_str).collect();
        bail!(
            "branch {branch} has changes graft {name} does not ({}{}); appending would undo them. Bring them into the graft, then pass --parent {branch} to build on the branch as it is; or materialize to a new branch",
            shown.join(", "),
            if undone.len() > shown.len() {
                ", ..."
            } else {
                ""
            }
        );
    }
    Ok(tip.clone())
}

/// The changes `diffs` make to the graft's base, as edits to its tree.
fn edits(diffs: &[FileDiff]) -> Vec<graft_root::TreeEdit> {
    let mut edits: Vec<_> = diffs
        .iter()
        .map(|d| graft_root::TreeEdit {
            path: d.change.path.clone(),
            content: d.new.clone(),
            mode: d.mode,
        })
        .collect();
    // A path that turns into a directory (or the reverse) edits both a
    // path and one below it: the removal comes first, so the addition
    // writes over what is left rather than being removed with it.
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    edits
}

/// The graft's files as a tree of Root, written to its object store: the
/// tree a checkout of the base with the graft's changes written over it
/// would commit, without the checkout or the re-hashing of files this
/// graft did not touch.
fn tree_of_graft(
    ctx: &Ctx,
    record: &graft_store::GraftRecord,
    diffs: &[FileDiff],
) -> anyhow::Result<String> {
    ctx.located
        .repo
        .tree_with_edits(&record.base_commit, &edits(diffs))
        .context("writing the graft's files as a tree in Root")
}

/// Commits `tree` in Root with `message` and the author, trailers and
/// signing `args` ask for; returns the commit.
fn create_commit(
    ctx: &Ctx,
    tree: &str,
    parent: &CommitId,
    args: &MaterializeArgs,
    text: &str,
    name: &GraftName,
    id: &GraftId,
) -> anyhow::Result<CommitId> {
    let root = &ctx.located.record.path;
    let msg = prepared_message(root, args, text, name, id)?;
    let mut commit = Command::new("git");
    commit.arg("-C").arg(root).args(["commit-tree", tree]);
    commit.args(["-p", parent.as_str()]);
    commit.args(["-m", &msg]);
    if let Some(author) = &args.author {
        let (who, email) = split_author(author)?;
        commit
            .env("GIT_AUTHOR_NAME", who)
            .env("GIT_AUTHOR_EMAIL", email);
    }
    if ctx.located.repo.config_bool("commit.gpgsign") == Some(true) {
        commit.arg("-S");
    }
    let out = commit.output().context("running git commit-tree")?;
    if !out.status.success() {
        bail!(
            "git commit-tree failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .context("reading the new commit id")
}

/// The commit message `args` ask for as `git commit --cleanup=whitespace`
/// and `--trailer` would write it.
fn prepared_message(
    root: &Path,
    args: &MaterializeArgs,
    text: &str,
    name: &GraftName,
    id: &GraftId,
) -> anyhow::Result<String> {
    let mut trailers = args.trailer.clone();
    if !args.no_graft_trailer {
        trailers.push(format!("Graft: {name} {id}"));
    }
    // `git commit --cleanup=whitespace` strips the message the way
    // `git stripspace` does, then adds the trailers.
    let stripped = match stripped(text) {
        Some(stripped) => stripped,
        None => git_with_input(root, &["stripspace"], text.as_bytes())?,
    };
    if trailers.is_empty() {
        return Ok(stripped);
    }
    let mut command = vec!["interpret-trailers".to_owned()];
    command.extend(trailers.iter().map(|t| format!("--trailer={t}")));
    let command: Vec<&str> = command.iter().map(String::as_str).collect();
    git_with_input(root, &command, stripped.as_bytes())
}

/// `text` as `git stripspace` writes it, when that is the text itself with
/// one trailing newline, which is what it is for almost every message;
/// `None` when git has to strip something.
///
/// Skipping the `git stripspace` it would otherwise run costs more than the
/// strip does on a small graft.
fn stripped(text: &str) -> Option<String> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    if body.is_empty() {
        return None;
    }
    let mut blank_before = false;
    for (i, line) in body.split('\n').enumerate() {
        // Trailing whitespace, a leading blank line, two blank lines in a
        // row or a trailing blank line: git stripspace has work to do.
        if line.trim_end() != line || (line.is_empty() && (i == 0 || blank_before)) {
            return None;
        }
        blank_before = line.is_empty();
    }
    if blank_before {
        return None;
    }
    Some(format!("{body}\n"))
}

/// `Name <email>` split in two, as `git commit --author` reads it.
fn split_author(author: &str) -> anyhow::Result<(&str, &str)> {
    let (name, rest) = author
        .split_once('<')
        .map_or((None, None), |(n, r)| (Some(n), Some(r)));
    let (Some(name), Some(email)) = (name, rest.and_then(|r| r.split_once('>'))) else {
        bail!("--author takes `Name <email>`, not {author}");
    };
    let (name, email) = (name.trim(), email.0.trim());
    if name.is_empty() || email.is_empty() {
        bail!("--author takes `Name <email>`, not {author}");
    }
    Ok((name, email))
}

/// `git` in `dir` with `input` on stdin; returns stdout with its last
/// newline kept.
fn git_with_input(dir: &Path, args: &[&str], input: &[u8]) -> anyhow::Result<String> {
    use std::io::Write as _;

    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("running git")?;
    let mut stdin = child.stdin.take().context("git took no input")?;
    stdin.write_all(input).context("writing to git")?;
    drop(stdin);
    let out = child.wait_with_output().context("running git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Points `refs/heads/<branch>` at `commit`, provided the branch is still
/// what `tip` says (or still absent when `tip` is `None`). Nothing is
/// changed if it is not, so a concurrent update is never overwritten and a
/// failure before this leaves no branch behind.
fn set_branch(
    ctx: &Ctx,
    branch: &str,
    commit: &CommitId,
    tip: Option<&CommitId>,
) -> anyhow::Result<()> {
    let refname = format!("refs/heads/{branch}");
    let repo = &ctx.located.repo;
    if repo.head_ref()?.as_deref() == Some(refname.as_str()) {
        bail!(
            "branch {branch} is checked out in Root; choose another branch name (Root's working tree is never written by materialize)"
        );
    }
    let expect = match tip {
        Some(tip) => graft_root::RefExpect::At(tip),
        None => graft_root::RefExpect::Missing,
    };
    repo.set_ref(
        &refname,
        commit,
        expect,
        &format!("graft: materialize {branch}"),
    )
    .with_context(|| format!("recording branch {branch} in Root"))?;
    Ok(())
}

/// Commits the graft's files as a tree of Root and points `branch` (whose
/// tip is `tip`, if it exists) at the commit, then pushes it if asked.
fn commit_branch(
    ctx: &Ctx,
    record: &graft_store::GraftRecord,
    args: &MaterializeArgs,
    branch: &str,
    tip: Option<&CommitId>,
    diffs: &[FileDiff],
    out: &mut Output,
) -> anyhow::Result<()> {
    let name = &record.name;
    let root = &ctx.located.record.path;
    let tree = crate::timing::time("materialize:tree", || tree_of_graft(ctx, record, diffs))?;
    // Where git's path commits: on what --parent names, else on the branch
    // being appended to, else on the graft's base.
    let parent = match (&args.parent, tip) {
        (Some(rev), _) => ctx.located.repo.resolve_commit(rev)?,
        (None, Some(tip)) => append_onto(record, branch, tip, root, &tree)?,
        (None, None) => record.base_commit.clone(),
    };
    let up_to_date = tip.is_some_and(|t| {
        args.parent.is_none() && ctx.located.repo.tree_of(t).is_ok_and(|have| have == tree)
    });
    let commit = if up_to_date {
        let tip = tip.cloned().unwrap_or_else(|| record.base_commit.clone());
        let _ = writeln!(
            out.stdout,
            "Branch {branch} already has graft {name}'s files ({})",
            tip.short(12)
        );
        tip
    } else {
        let commit = create_commit(
            ctx,
            &tree,
            &parent,
            args,
            &message(args, name)?,
            name,
            &record.id,
        )?;
        set_branch(ctx, branch, &commit, tip)?;
        let verb = if tip.is_some() {
            "Added a commit to branch"
        } else {
            "Materialized graft {name} as branch"
        };
        let _ = writeln!(
            out.stdout,
            "{} {branch} ({})",
            verb.replace("{name}", name.as_str()),
            commit.short(12)
        );
        commit
    };
    if let Some(remote) = &args.push {
        let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
        crate::timing::time("materialize:push-origin", || {
            git(root, &["push", "-q", remote, &refspec])
        })
        .with_context(|| {
            format!(
                "branch {branch} ({}) is in Root, but pushing it to {remote} failed",
                commit.short(12)
            )
        })?;
        let _ = writeln!(out.stdout, "Pushed {branch} to {remote}");
    }
    Ok(())
}

/// The branch of Root, or remote-tracking branch of Root or of the graft,
/// whose files are exactly graft `record`'s, other than the graft's own
/// branch, which pruning removes: work pruning would otherwise lose that
/// is safe there (put there by `graft materialize`, or pushed).
pub(crate) fn saved_on(
    ctx: &Ctx,
    record: &graft_store::GraftRecord,
) -> anyhow::Result<Option<String>> {
    let mut sink = Output::default();
    let diffs = changes(ctx, record, &mut sink)?;
    let scratch = Scratch::new(ctx, &record.base_commit)?;
    apply_changes(ctx, record, &scratch.path, &diffs)?;
    git(&scratch.path, &["add", "-A", "--force"])?;
    let tree = git(&scratch.path, &["write-tree"])?;
    let own = graft_root::worktree::live_ref(&record.name);
    let graft_dir = ctx.dir(record);
    let mut places = vec![(
        ctx.located.record.path.clone(),
        vec!["refs/heads", "refs/remotes"],
    )];
    // A graft with its own repository (not registered in Root, ADR 0036)
    // loses its branches when pruned, but not what it pushed.
    if graft_dir.join(".git").is_dir() {
        places.push((graft_dir, vec!["refs/remotes"]));
    }
    for (dir, prefixes) in places {
        let mut args = vec!["for-each-ref", "--format=%(tree) %(refname)"];
        args.extend(prefixes);
        let Ok(listed) = git(&dir, &args) else {
            continue;
        };
        for line in listed.lines() {
            if let Some((t, reference)) = line.split_once(' ')
                && t == tree
                && reference != own
            {
                let short = reference
                    .strip_prefix("refs/heads/")
                    .or_else(|| reference.strip_prefix("refs/remotes/"))
                    .unwrap_or(reference);
                return Ok(Some(short.to_owned()));
            }
        }
    }
    Ok(None)
}

/// Every file under `dir`, relative, except `.git`.
fn walk(dir: &Path) -> anyhow::Result<BTreeSet<PathBuf>> {
    let mut out = BTreeSet::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(dir.join(&rel))
            .with_context(|| format!("reading {}", dir.join(&rel).display()))?
        {
            let e = e?;
            if rel.as_os_str().is_empty() && e.file_name() == ".git" {
                continue;
            }
            let p = rel.join(e.file_name());
            if e.file_type()?.is_dir() {
                stack.push(p);
            } else {
                out.insert(p);
            }
        }
    }
    Ok(out)
}

/// `dir/rel`, refusing a path whose existing parent resolves outside `dir`.
fn inside(dir: &Path, rel: &Path) -> anyhow::Result<PathBuf> {
    let root = dir.canonicalize()?;
    let full = root.join(rel);
    let mut existing = full.parent().unwrap_or(&root).to_owned();
    while !existing.exists() {
        existing = existing.parent().unwrap_or(&root).to_owned();
    }
    if !existing.canonicalize()?.starts_with(&root) {
        bail!("{} leaves the graft", rel.display());
    }
    Ok(full)
}

/// Removes empty directories from `start` up to (not including) `root`.
fn prune_empty(root: &Path, start: &Path) {
    let mut d = start.to_owned();
    while d.starts_with(root) && d != root {
        if std::fs::remove_dir(&d).is_err() {
            break;
        }
        if !d.pop() {
            break;
        }
    }
}

/// `graft import`.
pub(crate) fn import(args: &ImportArgs, env: &Environment) -> anyhow::Result<Output> {
    let name = parse_name(&args.name)?;
    let ctx = open(env)?;
    let record = find(&ctx.located.store, &name)?;
    if record.state != GraftState::Live {
        bail!(
            "graft {name} is {}; only live grafts can import",
            record.state
        );
    }
    crate::grafts::ensure_writable(&record, "be imported into")?;
    let mut out = Output::default();
    let scratch;
    let source = match (&args.dir, &args.branch) {
        (Some(d), _) => d
            .canonicalize()
            .with_context(|| format!("reading {}", d.display()))?,
        (None, Some(rev)) => {
            let commit = ctx.located.repo.resolve_commit(rev)?;
            scratch = Scratch::new(&ctx, &commit)?;
            scratch.path.clone()
        }
        (None, None) => bail!("give --dir or --branch"),
    };
    let target = if record.backend.is_virtual() {
        daemon(&ctx.home, &mut out)?.mount(&ctx.located.record.id, &name)?
    } else {
        ctx.dir(&record)
    };
    // What the graft has now: its base's files, with its own adds and
    // deletes. Ignored files and layers are not part of it.
    let listed = git(
        &ctx.located.record.path,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            "-z",
            record.base_commit.as_str(),
        ],
    )?;
    let mut current: BTreeSet<PathBuf> = listed
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    for d in changes(&ctx, &record, &mut out)? {
        match d.change.kind {
            ChangeKind::Deleted => {
                current.remove(&d.change.path);
            }
            _ => {
                current.insert(d.change.path);
            }
        }
    }
    let wanted = walk(&source)?;
    let (mut written, mut removed) = (0, 0);
    for rel in &wanted {
        let src = source.join(rel);
        let (bytes, link) = read_entry(&src)?.unwrap_or_default();
        let dst = inside(&target, rel)?;
        if read_entry(&dst)?.as_ref() != Some(&(bytes.clone(), link)) {
            write_entry(&dst, Some(&bytes), link)?;
            written += 1;
        }
        if !link {
            let mode = std::fs::metadata(&src)?.permissions().mode() & 0o777;
            let have = std::fs::metadata(&dst)?.permissions().mode() & 0o777;
            if (mode & 0o111 != 0) != (have & 0o111 != 0) {
                std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(mode))?;
                written += 1;
            }
        }
    }
    for rel in current.difference(&wanted) {
        let dst = inside(&target, rel)?;
        if std::fs::symlink_metadata(&dst).is_ok() {
            write_entry(&dst, None, false)?;
            removed += 1;
            if let Some(parent) = dst.parent() {
                prune_empty(&target, parent);
            }
        }
    }
    let _ = writeln!(
        out.stdout,
        "Imported {} into graft {name}: {written} written, {removed} removed",
        args.dir.as_ref().map_or_else(
            || args.branch.clone().unwrap_or_default(),
            |d| d.display().to_string()
        )
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::stripped;

    /// What `git stripspace` makes of `text`.
    fn stripspace(text: &str) -> String {
        use std::io::Write as _;

        let mut child = std::process::Command::new("git")
            .arg("stripspace")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("git is installed");
        child
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(text.as_bytes())
            .expect("writing to git");
        let out = child.wait_with_output().expect("running git");
        assert!(out.status.success());
        String::from_utf8(out.stdout).expect("git writes UTF-8")
    }

    #[test]
    fn the_message_is_stripped_exactly_as_git_stripspace_strips_it() {
        let cases = [
            "chore: materialize graft a",
            "chore: materialize graft a\n",
            "feat(x): title\n\nWhy it changed, wrapped at 72 characters because\nthat is what the guide asks for.\n",
            "one\n\n\ntwo\n",
            "one\n\n two\n",
            "no newline at the end",
            "trailing spaces  \nkept? no\n",
            "  \n",
            "\n",
            "",
            "line\r\nwith crlf\r\n",
            "\ttabbed\n",
            "one\n \ntwo\n",
            "one\n\n\n\n",
        ];
        for text in cases {
            let git = stripspace(text);
            if let Some(have) = stripped(text) {
                assert_eq!(have, git, "fast path for {text:?}");
            } else {
                // Only when git would change the text.
                let body = text.strip_suffix('\n').unwrap_or(text);
                assert_ne!(
                    git,
                    format!("{body}\n"),
                    "{text:?} did not need git, but was sent to it"
                );
            }
        }
    }
}
