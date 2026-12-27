//! Git state for a graft's working tree (ADR 0003).
//!
//! A reflink graft is a small, standalone git repository whose object store
//! is Root's (via `objects/info/alternates`), checked out at a base commit on
//! its own branch `graft/<name>`. This module creates that repository,
//! materialises its files, and answers questions about it: what changed
//! since the base, and whether pruning it would lose work.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gix::bstr::{BStr, BString, ByteSlice};
use gix::diff::blob::unified_diff::{ConsumeHunk, ContextSize, DiffLineKind, HunkHeader};
use gix::diff::blob::{Algorithm, Diff, InternedInput, UnifiedDiff};
use gix::filter::plumbing::pipeline::convert::to_worktree::Options as ToWorktreeOptions;
use gix::index::entry::{Mode, Stage, Stat};
use graft_core::{CommitId, GraftId, GraftName};

use crate::{Repo, Result, RootError, git_err, to_commit_id};

/// A file a [`FileCloner`] just created, with its source still open.
///
/// Both are handed back open so the caller can read their stats with
/// `fstat` instead of walking both paths again: `dest` for the index entry
/// the graft will record, `source` to prove the file did not change while
/// it was being copied.
#[derive(Debug)]
pub struct Cloned {
    /// The new file.
    pub dest: std::fs::File,
    /// The file it was cloned from.
    pub source: std::fs::File,
}

/// Clones a file sharing data blocks where the filesystem allows. Supplied
/// by the filesystem backend so this crate stays free of platform code.
pub trait FileCloner: Sync {
    /// Creates `dst` (which does not exist) with the contents and
    /// permissions of `src`.
    ///
    /// # Errors
    ///
    /// Any I/O error; the caller falls back to writing from the object store.
    fn clone_file(&self, src: &Path, dst: &Path) -> std::io::Result<Cloned>;

    /// Called once before the first [`FileCloner::clone_file`] with how
    /// many files are about to be cloned and their total size in bytes, so
    /// an implementation that has to copy can say what that costs before
    /// it starts. The size comes from Root's index, so it is approximate.
    fn will_clone(&self, files: u64, bytes: u64) {
        let _ = (files, bytes);
    }
}

/// What [`create_worktree`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckoutStats {
    /// Files cloned from Root's working tree.
    pub cloned: u64,
    /// Files written from the object store.
    pub written: u64,
    /// Symbolic links created.
    pub symlinks: u64,
    /// Submodule directories created (left empty, as `git clone` does).
    pub submodules: u64,
    /// Bytes of the files written and cloned, as the stat each one already
    /// took reports it: the size of the tree, to git's own precision.
    pub bytes: u64,
    /// Paths that collided with an earlier path (case-insensitive
    /// filesystems) and were skipped, as git does with a warning.
    pub collisions: Vec<String>,
}

/// The name of the branch a graft's HEAD points at.
#[must_use]
pub fn branch_name(name: &GraftName) -> String {
    format!("graft/{name}")
}

/// The Root ref that keeps a graft's base commit reachable.
#[must_use]
pub fn pin_ref(id: GraftId) -> String {
    format!("refs/graft/{id}")
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> RootError + '_ {
    move |source| RootError::Io {
        path: path.to_owned(),
        source,
    }
}

fn boxed(
    e: impl std::error::Error + Send + Sync + 'static,
) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(e)
}

fn oid(id: &CommitId) -> Result<gix::ObjectId> {
    gix::ObjectId::from_hex(id.as_str().as_bytes())
        .map_err(|e| git_err("parsing a commit id")(boxed(e)))
}

/// How status names a publication ref: `origin/main` for the graft's
/// remote-tracking refs, `main in Root` for Root's branches.
fn publication_name(name: &BStr, prefix: &str) -> String {
    let short = name.strip_prefix(prefix.as_bytes()).unwrap_or(name);
    if prefix == "refs/heads/" {
        format!("{} in Root", short.to_str_lossy())
    } else {
        short.to_str_lossy().into_owned()
    }
}

/// Escapes a value for a double-quoted git config string.
pub(crate) fn config_quote(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 2);
    out.push(b'"');
    for &b in value {
        match b {
            b'"' | b'\\' => {
                out.push(b'\\');
                out.push(b);
            }
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            _ => out.push(b),
        }
    }
    out.push(b'"');
    out
}

impl Repo {
    /// Creates `refs/graft/<id>` in Root pointing at `commit`, so `git gc`
    /// never prunes a live graft's base. Overwrites an existing pin.
    ///
    /// # Errors
    ///
    /// If the ref cannot be written.
    pub fn pin(&self, id: GraftId, commit: &CommitId, name: &GraftName) -> Result<()> {
        self.repo
            .reference(
                pin_ref(id).as_str(),
                oid(commit)?,
                gix::refs::transaction::PreviousValue::Any,
                format!("graft: pin base of {name}"),
            )
            .map_err(|e| git_err("writing a graft pin ref")(boxed(e)))?;
        Ok(())
    }

    /// Deletes `refs/graft/<id>`. Succeeds if it does not exist.
    ///
    /// # Errors
    ///
    /// If the ref exists but cannot be deleted.
    pub fn unpin(&self, id: GraftId) -> Result<()> {
        use gix::refs::transaction::{Change, PreviousValue, RefEdit, RefLog};
        let name = pin_ref(id);
        let existing = self
            .repo
            .try_find_reference(name.as_str())
            .map_err(|e| git_err("reading a graft pin ref")(boxed(e)))?;
        let Some(existing) = existing else {
            return Ok(());
        };
        self.repo
            .edit_reference(RefEdit {
                change: Change::Delete {
                    expected: PreviousValue::Any,
                    log: RefLog::AndReference,
                },
                name: existing.name().to_owned(),
                deref: false,
            })
            .map_err(|e| git_err("deleting a graft pin ref")(boxed(e)))?;
        Ok(())
    }

    /// The commit a pin ref points at, if it exists.
    ///
    /// # Errors
    ///
    /// If refs cannot be read.
    pub fn pinned(&self, id: GraftId) -> Result<Option<CommitId>> {
        let found = self
            .repo
            .try_find_reference(pin_ref(id).as_str())
            .map_err(|e| git_err("reading a graft pin ref")(boxed(e)))?;
        match found {
            Some(mut r) => {
                let target = r
                    .peel_to_id()
                    .map_err(|e| git_err("peeling a graft pin ref")(boxed(e)))?;
                Ok(Some(to_commit_id(target.detach())?))
            }
            None => Ok(None),
        }
    }
}

/// One file of the base tree, and where its contents will come from.
///
/// The path is borrowed from the index the plan was built from: a graft of a
/// large tree has one of these per file, so owning the path (and Root's
/// working-tree path) would cost a heap allocation and a `PathBuf` per file,
/// which is most of a large graft's peak memory.
struct Job<'a> {
    path: &'a BStr,
    mode: Mode,
    id: gix::ObjectId,
    /// Root's working-tree copy, when Root's index says it holds exactly
    /// this blob. `None` writes the file from the object store instead.
    clone_from: Option<RootCopy>,
}

/// What Root's index says about a file a graft may copy from Root.
#[derive(Clone, Copy)]
struct RootCopy {
    /// The stat Root's index recorded for it.
    stat: Stat,
    /// Its modification time is at or after the index's own timestamp, so a
    /// match proves nothing about the contents (git's racy-git rule, see
    /// `Documentation/technical/racy-git.txt`). Such a file is hashed before
    /// it is copied; one with a clean filter hashes to something else and is
    /// written from the object store.
    racy: bool,
}

fn validate_path(path: &BStr) -> Result<()> {
    let bad = |reason: String| RootError::UnsafePath {
        path: path.to_string(),
        reason,
    };
    let opts = gix::validate::path::component::Options::default();
    for component in path.split(|&b| b == b'/') {
        let mode = None;
        gix::validate::path::component(component.as_bstr(), mode, opts)
            .map_err(|e| bad(e.to_string()))?;
    }
    Ok(())
}

fn rel_to_path(rela: &BStr) -> Result<PathBuf> {
    gix::path::from_bstr(rela)
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| git_err("converting a tree path")(boxed(e)))
}

/// The inode change time of every tracked path, taken before something runs in
/// a checkout so that what it wrote can be found afterwards.
#[derive(Debug, Default)]
pub struct ChangeTimes(HashMap<PathBuf, (u64, u32)>);

/// The inode's last change time, which no process can set back.
fn changed_at(meta: &std::fs::Metadata) -> (u64, u32) {
    let secs = u64::try_from(meta.ctime()).unwrap_or_default();
    let nsecs = u32::try_from(meta.ctime_nsec().max(0)).unwrap_or_default();
    (secs, nsecs)
}

fn write_config(root: &Repo, git_dir: &Path) -> Result<()> {
    let mut config: Vec<u8> = Vec::new();
    config.extend_from_slice(
        b"# Written by graft. Includes Root's config, then overrides.\n[include]\n\tpath = ",
    );
    config.extend_from_slice(&config_quote(&graft_core::path_to_bytes(
        &root.repo.common_dir().join("config"),
    )));
    config.extend_from_slice(
        b"\n[core]\n\tbare = false\n\tlogallrefupdates = true\n[remote \"root\"]\n\turl = ",
    );
    config.extend_from_slice(&config_quote(&graft_core::path_to_bytes(&root.workdir)));
    config.extend_from_slice(b"\n\tfetch = +refs/heads/*:refs/remotes/root/*\n");
    let path = git_dir.join("config");
    std::fs::write(&path, config).map_err(io_err(&path))
}

/// Creates the graft's `.git` directory in `dest` (which must exist and be
/// empty), sharing Root's object store.
fn init_git_dir(root: &Repo, dest: &Path, branch: &str, base: &CommitId) -> Result<()> {
    init_git_dir_at(root, &dest.join(".git"), branch, base)
}

/// Refuses Roots that set `core.worktree`: a graft's config includes
/// Root's, so the setting would point the graft at Root's working tree.
pub(crate) fn refuse_core_worktree(root: &Repo) -> Result<()> {
    if root
        .repo
        .config_snapshot()
        .string("core.worktree")
        .is_some()
    {
        return Err(RootError::Unsupported {
            reason: "Roots that set core.worktree are not supported".to_owned(),
        });
    }
    Ok(())
}

/// Creates a graft's git directory at `git_dir`, sharing Root's object
/// store.
fn init_git_dir_at(root: &Repo, git_dir: &Path, branch: &str, base: &CommitId) -> Result<()> {
    refuse_core_worktree(root)?;
    let git_dir = git_dir.to_owned();
    for dir in [
        git_dir.join("objects/info"),
        git_dir.join("objects/pack"),
        git_dir
            .join("refs/heads")
            .join(branch)
            .parent()
            .map(Path::to_owned)
            .unwrap_or_default(),
        git_dir.join("refs/tags"),
        git_dir.join("info"),
    ] {
        std::fs::create_dir_all(&dir).map_err(io_err(&dir))?;
    }
    let write = |rel: &str, data: &[u8]| {
        let path = git_dir.join(rel);
        std::fs::write(&path, data).map_err(io_err(&path))
    };
    write("HEAD", format!("ref: refs/heads/{branch}\n").as_bytes())?;
    write(
        &format!("refs/heads/{branch}"),
        format!("{base}\n").as_bytes(),
    )?;
    write(
        "description",
        b"A graft. See https://github.com/404khai/graft\n",
    )?;

    let objects = root.repo.common_dir().join("objects");
    let objects = objects.canonicalize().map_err(io_err(&objects))?;
    let mut alternates = graft_core::path_to_bytes(&objects);
    alternates.push(b'\n');
    write("objects/info/alternates", &alternates)?;

    for (from, to) in [("shallow", "shallow"), ("info/exclude", "info/exclude")] {
        let source = root.repo.common_dir().join(from);
        if source.is_file() {
            let target = git_dir.join(to);
            std::fs::copy(&source, &target).map_err(io_err(&target))?;
        }
    }
    write_config(root, &git_dir)
}

/// Attaches a graft's private repository to `dest`, a working tree that
/// already exists with files of its own (ADR 0051: `graft adopt`).
///
/// The repository is the one [`create_worktree`] would build — the base
/// commit on `branch`, sharing Root's object store — but no file is written
/// or touched: the index lists the base tree, so `git status` and `graft
/// diff` report exactly the files `dest` holds differently.
///
/// # Errors
///
/// [`RootError::AlreadyExists`] if `dest` already has a repository or is not
/// a directory, plus the errors of [`create_worktree`]. On error `dest` is
/// left as it was found.
pub fn attach_worktree(root: &Repo, dest: &Path, branch: &str, base: &CommitId) -> Result<()> {
    if !dest.is_dir() {
        return Err(RootError::AlreadyExists {
            reason: format!("{} is not a directory", dest.display()),
        });
    }
    if dest.join(".git").symlink_metadata().is_ok() {
        return Err(RootError::AlreadyExists {
            reason: format!("{} already has a .git", dest.display()),
        });
    }
    init_git_dir(root, dest, branch, base)?;
    let graft = match gix::open(dest) {
        Ok(graft) => graft,
        Err(e) => {
            remove_git_dir(dest);
            return Err(git_err("opening the adopted graft")(boxed(e)));
        }
    };
    let tree = match graft
        .find_commit(oid(base)?)
        .map_err(|e| git_err("reading the base commit")(boxed(e)))
        .and_then(|c| {
            c.tree_id()
                .map_err(|e| git_err("reading the base tree")(boxed(e)))
        }) {
        Ok(tree) => tree.detach(),
        Err(e) => {
            remove_git_dir(dest);
            return Err(e);
        }
    };
    // No stat data: git hashes each file once on the first status and
    // writes the real stats back, so only the changed files stay uncached.
    let written = graft
        .index_from_tree(&tree)
        .map_err(|e| git_err("building the graft index")(boxed(e)))
        .and_then(|index| with_cache_tree(&graft, &index, tree))
        .and_then(|mut index| {
            index
                .write(gix::index::write::Options::default())
                .map_err(|e| git_err("writing the graft index")(boxed(e)))
        });
    if let Err(e) = written {
        remove_git_dir(dest);
        return Err(e);
    }
    Ok(())
}

/// Removes the `.git` directory [`attach_worktree`] made in `dest`.
fn remove_git_dir(dest: &Path) {
    let git_dir = dest.join(".git");
    if let Err(e) = std::fs::remove_dir_all(&git_dir) {
        tracing::warn!(path = %git_dir.display(), error = %e, "could not remove a failed adoption's .git");
    }
}

/// Builds the graft's working tree at `dest` checked out at `base`, on
/// branch `branch`, sharing Root's object store (ADR 0003).
///
/// `dest` must not exist. Files whose Root working-tree copy is known to
/// hold the base blob are created with `cloner`; every other file is written
/// from the object store through the git filter pipeline. On error, `dest`
/// may be partially populated and the caller should remove it.
///
/// # Errors
///
/// [`RootError::UnsafePath`] if the tree contains a path that could escape
/// the working tree, [`RootError::Unsupported`] for unsupported Root
/// configurations, plus I/O and git errors.
pub fn create_worktree(
    root: &Repo,
    dest: &Path,
    branch: &str,
    base: &CommitId,
    cloner: &dyn FileCloner,
) -> Result<CheckoutStats> {
    let started = std::time::Instant::now();
    let lap = |stage: &str| {
        tracing::debug!(
            stage,
            elapsed_ms = started.elapsed().as_millis(),
            "create_worktree"
        );
    };
    std::fs::create_dir(dest).map_err(io_err(dest))?;
    init_git_dir(root, dest, branch, base)?;
    let graft = gix::open(dest).map_err(|e| git_err("opening the new graft")(boxed(e)))?;

    let tree = graft
        .find_commit(oid(base)?)
        .map_err(|e| git_err("reading the base commit")(boxed(e)))?
        .tree_id()
        .map_err(|e| git_err("reading the base tree")(boxed(e)))?
        .detach();
    let mut index = graft
        .index_from_tree(&tree)
        .map_err(|e| git_err("building the graft index")(boxed(e)))?;
    // The filter pipeline reads .gitattributes from the index while the
    // working tree is still empty, so persist the index first.
    index
        .write(gix::index::write::Options::default())
        .map_err(|e| git_err("writing the graft index")(boxed(e)))?;

    lap("initial index written");
    let jobs = plan(root, &index)?;
    lap("planned");
    let (files, bytes) = jobs
        .iter()
        .filter_map(|j| j.clone_from.as_ref())
        .fold((0, 0), |(n, b), copy| {
            (n + 1, b + u64::from(copy.stat.size))
        });
    cloner.will_clone(files, bytes);
    let (stats, mut file_stats) = materialize(&graft, &root.workdir, dest, &jobs, cloner)?;
    lap("files materialized");

    // Record real stats so `git status` in the graft is clean without
    // rehashing every file. `materialize` took each stat from the open
    // descriptor it wrote through, so only files it did not create (a
    // collision, a symlink, a skipped special file) are stat'd here.
    let skipped: HashSet<&str> = stats.collisions.iter().map(String::as_str).collect();
    let mut made = file_stats.drain(..).peekable();
    for (i, (entry, path)) in index.entries_mut_with_paths().enumerate() {
        if skipped.contains(path.to_str_lossy().as_ref()) {
            continue;
        }
        while made.next_if(|&(at, _)| at < i).is_some() {}
        if let Some(&(at, stat)) = made.peek()
            && at == i
        {
            entry.stat = stat;
            made.next();
            continue;
        }
        let file = dest.join(rel_to_path(path)?);
        let meta = gix::index::fs::Metadata::from_path_no_follow(&file).map_err(io_err(&file))?;
        entry.stat = Stat::from_fs(&meta).map_err(|e| git_err("reading file times")(boxed(e)))?;
    }
    debug_assert!(made.next().is_none(), "every stat belongs to an entry");
    lap("stats collected");
    write_index_with_cache_tree(&graft, &index, tree)?;
    lap("final index written");
    Ok(stats)
}

fn plan<'a>(root: &Repo, index: &'a gix::index::File) -> Result<Vec<Job<'a>>> {
    let root_index = root
        .repo
        .index_or_empty()
        .map_err(|e| git_err("reading Root's index")(boxed(e)))?;
    // git's racy-git rule: an entry modified in the same second the index was
    // written cannot be trusted on its stat alone.
    let index_time = root_index.timestamp().unix_seconds();
    let racy = |stat: &Stat| i64::from(stat.mtime.secs) >= index_time;
    let changed_attributes = changed_attribute_dirs(root, &root_index, index);

    // Both indexes are in path order, so a single walk over Root's entries
    // matches every graft entry without a per-file map (Root's index is as
    // large as the tree: a map of it is several megabytes on a large graft).
    let mut jobs = Vec::with_capacity(index.entries().len());
    let mut roots = root_index.entries().iter().peekable();
    for entry in index.entries() {
        let path = entry.path(index);
        validate_path(path)?;
        while let Some(candidate) = roots.peek() {
            match candidate.path(&root_index).cmp(path) {
                std::cmp::Ordering::Less => {
                    roots.next();
                }
                _ => break,
            }
        }
        let clone_from = match roots.peek() {
            Some(candidate)
                if candidate.path(&root_index) == path
                    && candidate.stage() == Stage::Unconflicted
                    && candidate.id == entry.id
                    && candidate.mode == entry.mode
                    && matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
                    && !changed_attributes.iter().any(|dir| path.starts_with(dir)) =>
            {
                Some(RootCopy {
                    stat: candidate.stat,
                    racy: racy(&candidate.stat),
                })
            }
            _ => None,
        };
        jobs.push(Job {
            path,
            mode: entry.mode,
            id: entry.id,
            clone_from,
        });
    }
    Ok(jobs)
}

/// Whether Root's working-tree copy of `job` can be copied: its stat must
/// still be the one Root's index recorded, and an entry git calls racy — one
/// whose modification time is at or after the index's own timestamp, so the
/// stat proves nothing (racy-git.txt) — must hash to the blob the entry names.
///
/// This is the question a status walk of Root's whole tree used to answer
/// before planning (ADR 0066). Asked here, it costs one stat per file, on the
/// worker that would copy it, alongside the copy instead of before it.
///
/// A racy file is hashed as it is on disk. When a clean filter or eol
/// conversion applies, that hash differs from the blob, so such a file is
/// written from the object store: never a false match, occasionally a copy
/// that was possible.
fn root_copy_is_intact(root: &Path, job: &Job<'_>, copy: &RootCopy) -> bool {
    let Ok(path) = rel_to_path(job.path) else {
        return false;
    };
    let source = root.join(path);
    if !stat_of_path(&source).is_ok_and(|now| now.matches(&copy.stat, stat_options())) {
        return false;
    }
    !copy.racy || hash_file(&source, job.id.kind()).is_ok_and(|id| id == job.id)
}

/// The object id git would give a blob holding this file's bytes as they are.
fn hash_file(path: &Path, hash: gix::hash::Kind) -> std::io::Result<gix::ObjectId> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut progress = gix::progress::Discard;
    let interrupted = std::sync::atomic::AtomicBool::new(false);
    // `blob <len>\0` and the bytes: the object id, not a bare content hash.
    let id = gix::objs::compute_stream_hash(
        hash,
        gix::objs::Kind::Blob,
        &mut file,
        len,
        &mut progress,
        &interrupted,
    )
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut extra = [0u8; 1];
    if file.read(&mut extra)? != 0 {
        return Err(std::io::Error::other("a file grew while it was hashed"));
    }
    Ok(id)
}

/// Directories whose `.gitattributes` differs between Root's working tree
/// and `index`. Root's copies of files below them were converted under
/// other attributes, so they may not hold what `index` checks out. Each
/// directory is empty for the top level or ends in `/`.
fn changed_attribute_dirs<'a>(
    root: &Repo,
    root_index: &'a gix::index::File,
    index: &'a gix::index::File,
) -> Vec<&'a BStr> {
    // The whole-tree status walk this used to take is gone (ADR 0066): only
    // the attribute files are asked about their working-tree copy, which is
    // a handful of stats instead of one per file.
    let attributes = |index: &'a gix::index::File| -> HashMap<&'a BStr, (gix::ObjectId, Stat)> {
        index
            .entries()
            .iter()
            .map(|e| (e.path(index), e))
            .filter(|(path, e)| {
                e.stage() == Stage::Unconflicted
                    && (*path == ".gitattributes" || path.ends_with(b"/.gitattributes"))
            })
            .map(|(path, e)| (path, (e.id, e.stat)))
            .collect()
    };
    let in_root = attributes(root_index);
    let in_base = attributes(index);
    // Root's copy was converted under its index's attributes, unless the
    // file itself has been rewritten since (or cannot be trusted on its stat).
    let modified = |path: &BStr, stat: &Stat| -> bool {
        let Ok(file) = rel_to_path(path) else {
            return true;
        };
        match stat_of_path(&root.workdir.join(file)) {
            Ok(now) => !now.matches(stat, stat_options()),
            Err(_) => true,
        }
    };
    in_root
        .iter()
        .filter(|&(path, (id, stat))| {
            modified(path, stat) || in_base.get(path).map(|b| &b.0) != Some(id)
        })
        .map(|(path, _)| *path)
        .chain(
            in_base
                .keys()
                .filter(|path| !in_root.contains_key(*path))
                .copied(),
        )
        .map(|path| path[..path.len() - ".gitattributes".len()].as_bstr())
        .collect()
}

/// Jobs paired with the position of their entry in the graft's index, so a
/// stat produced while creating one lands in the right entry.
type IndexedJobs<'a, 'j> = Vec<(usize, &'a Job<'j>)>;

/// Files per group ceiling, so one huge flat directory still spreads
/// across workers.
const FILES_PER_GROUP: usize = 256;

/// Buffer for writing one file from an object: large enough to keep syscalls
/// down on a big blob, small enough that peak memory does not follow the
/// file's size.
const COPY_BUFFER: usize = 64 * 1024;

/// Splits `files` (in index order, which is path order) into runs of at
/// most [`FILES_PER_GROUP`] files that stay inside one directory.
///
/// Handing whole directories to a worker is what makes copying fast on
/// filesystems that serialize dentry inserts per directory (ext4): two
/// threads creating files in the same directory contend, and the copy
/// loses most of the parallelism it was given.
fn directory_groups(files: &IndexedJobs<'_, '_>) -> Vec<std::ops::Range<usize>> {
    let parent = |i: usize| files[i].1.path.rfind_byte(b'/');
    let mut groups = Vec::new();
    let mut start = 0;
    for i in 1..=files.len() {
        if i == files.len() || i - start >= FILES_PER_GROUP || parent(i) != parent(start) {
            groups.push(start..i);
            start = i;
        }
    }
    groups
}

fn create_dirs(dest: &Path, jobs: &[Job<'_>]) -> Result<()> {
    let mut dirs: Vec<&BStr> = Vec::new();
    let mut seen: HashSet<&BStr> = HashSet::new();
    for job in jobs {
        let path = job.path.as_bstr();
        let mut end = 0;
        while let Some(pos) = path[end..].find_byte(b'/') {
            end += pos;
            let dir = path[..end].as_bstr();
            if seen.insert(dir) {
                dirs.push(dir);
            }
            end += 1;
        }
    }
    dirs.sort();
    for dir in dirs {
        let full = dest.join(rel_to_path(dir)?);
        match std::fs::create_dir(&full) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = std::fs::symlink_metadata(&full).map_err(io_err(&full))?;
                if !meta.is_dir() {
                    return Err(RootError::UnsafePath {
                        path: dir.to_string(),
                        reason: "is both a directory and a file in the tree".to_owned(),
                    });
                }
            }
            Err(e) => return Err(io_err(&full)(e)),
        }
    }
    Ok(())
}

/// How a working-tree stat must match the index's, as `git status` does.
fn stat_options() -> gix::index::entry::stat::Options {
    gix::index::entry::stat::Options::default()
}

fn open_new_file(dst: &Path, executable: bool) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // The umask still applies, as with git.
        opts.mode(if executable { 0o777 } else { 0o666 });
        // Never write through a symlink, even one created behind our back.
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = executable;
    opts.open(dst)
}

#[derive(Clone, Copy)]
enum Outcome {
    Cloned(Stat),
    Written(Stat),
    Symlink,
    Submodule,
    Collision,
}

fn write_from_object(
    pipeline: &mut gix::filter::Pipeline<'_>,
    repo: &gix::Repository,
    job: &Job,
    dst: &Path,
) -> Result<Outcome> {
    let blob = repo
        .find_blob(job.id)
        .map_err(|e| git_err("reading a blob")(boxed(e)))?;
    let converted = pipeline
        .convert_to_worktree(&blob.data, job.path, ToWorktreeOptions::default())
        .map_err(|e| git_err("applying git filters")(boxed(e)))?;
    let mut file = match open_new_file(dst, job.mode == Mode::FILE_EXECUTABLE) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(Outcome::Collision),
        Err(e) => return Err(io_err(dst)(e)),
    };
    // Streamed through fixed buffers, so a graft's peak memory does not grow
    // with the size of the largest file it writes from an object.
    let mut reader = std::io::BufReader::with_capacity(COPY_BUFFER, converted);
    let mut writer = std::io::BufWriter::with_capacity(COPY_BUFFER, &mut file);
    std::io::copy(&mut reader, &mut writer).map_err(io_err(dst))?;
    std::io::Write::flush(&mut writer).map_err(io_err(dst))?;
    drop(writer);
    let stat = stat_of(&file, dst)?;
    Ok(Outcome::Written(stat))
}

/// The index stat of a path, as Root's index records one.
fn stat_of_path(path: &Path) -> Result<Stat> {
    let meta = gix::index::fs::Metadata::from_path_no_follow(path).map_err(io_err(path))?;
    Stat::from_fs(&meta).map_err(|e| git_err("reading file times")(boxed(e)))
}

/// The index stat of an open file.
fn stat_of(file: &std::fs::File, path: &Path) -> Result<Stat> {
    let meta = gix::index::fs::Metadata::from_file(file).map_err(|e| io_err(path)(e))?;
    Stat::from_fs(&meta).map_err(|e| git_err("reading file times")(boxed(e)))
}

fn run_job(
    pipeline: &mut gix::filter::Pipeline<'_>,
    repo: &gix::Repository,
    cloner: &dyn FileCloner,
    root: &Path,
    dest: &Path,
    job: &Job<'_>,
) -> Result<Outcome> {
    let target = dest.join(rel_to_path(job.path)?);
    if let Some(expected) = &job.clone_from
        && root_copy_is_intact(root, job, expected)
    {
        let source = &root.join(rel_to_path(job.path)?);
        match cloner.clone_file(source, &target) {
            Ok(clone) => {
                // Stats come from the descriptors the copy itself used, so
                // neither path is walked again: the destination's becomes
                // the index entry, and the source's proves Root did not
                // rewrite the file while it was being copied.
                let dest_stat = stat_of(&clone.dest, &target);
                let source_changed = stat_of(&clone.source, source)
                    .map_or(true, |now| !now.matches(&expected.stat, stat_options()));
                drop(clone);
                if let (Ok(stat), false) = (dest_stat, source_changed) {
                    return Ok(Outcome::Cloned(stat));
                }
                // Root's copy changed while we cloned it; fall back.
                std::fs::remove_file(&target).map_err(io_err(&target))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Ok(Outcome::Collision);
            }
            Err(e) => {
                tracing::debug!(path = %target.display(), error = %e, "clone failed; writing from objects");
                let _ = std::fs::remove_file(&target);
            }
        }
    }
    write_from_object(pipeline, repo, job, &target)
}

/// Creates symlinks and submodule directories. Runs after every regular
/// file exists, so no file write can traverse a symlink from the tree.
fn run_late_job(repo: &gix::Repository, dest: &Path, job: &Job<'_>) -> Result<Outcome> {
    let target = dest.join(rel_to_path(job.path)?);
    let exists = |e: &std::io::Error| e.kind() == std::io::ErrorKind::AlreadyExists;
    if job.mode == Mode::COMMIT {
        return match std::fs::create_dir(&target) {
            Ok(()) => Ok(Outcome::Submodule),
            Err(e) if exists(&e) => Ok(Outcome::Collision),
            Err(e) => Err(io_err(&target)(e)),
        };
    }
    let blob = repo
        .find_blob(job.id)
        .map_err(|e| git_err("reading a symlink target")(boxed(e)))?;
    let link_target = rel_to_path(blob.data.as_bstr())?;
    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(&link_target, &target);
    #[cfg(not(unix))]
    let created: std::io::Result<()> = {
        let _ = &link_target;
        Err(std::io::ErrorKind::Unsupported.into())
    };
    match created {
        Ok(()) => Ok(Outcome::Symlink),
        Err(e) if exists(&e) => Ok(Outcome::Collision),
        Err(e) => Err(io_err(&target)(e)),
    }
}

fn materialize(
    graft: &gix::Repository,
    root_workdir: &Path,
    dest: &Path,
    jobs: &[Job<'_>],
    cloner: &dyn FileCloner,
) -> Result<(CheckoutStats, Vec<(usize, Stat)>)> {
    create_dirs(dest, jobs)?;
    // Regular files keep their job index so the stat each one produces
    // lands in the index entry it belongs to.
    let (files, late): (IndexedJobs<'_, '_>, IndexedJobs<'_, '_>) = jobs
        .iter()
        .enumerate()
        .partition(|(_, j)| matches!(j.mode, Mode::FILE | Mode::FILE_EXECUTABLE));

    let stats = Mutex::new(CheckoutStats::default());
    let record = |job: &Job<'_>, outcome: Outcome| {
        let mut s = stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match outcome {
            Outcome::Cloned(stat) => {
                s.cloned += 1;
                s.bytes += u64::from(stat.size);
            }
            Outcome::Written(stat) => {
                s.written += 1;
                s.bytes += u64::from(stat.size);
            }
            Outcome::Symlink => s.symlinks += 1,
            Outcome::Submodule => s.submodules += 1,
            Outcome::Collision => s.collisions.push(job.path.to_string()),
        }
    };

    let groups = directory_groups(&files);
    let mut file_stats = create_files(graft, root_workdir, dest, cloner, &files, &groups, &record)?;
    // Workers finish groups out of order; the caller walks entries in
    // index order, so the stats are sorted once here instead of being
    // scattered into a per-entry vector first.
    file_stats.sort_unstable_by_key(|&(at, _)| at);
    for (_, job) in late {
        let outcome = run_late_job(graft, dest, job)?;
        record(job, outcome);
    }
    Ok((
        stats
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        file_stats,
    ))
}

/// Creates every file in `files`, one directory group at a time on each of
/// up to 8 threads, and returns the index position and stat of each one it
/// made. Stops at the first error.
fn create_files(
    graft: &gix::Repository,
    root_workdir: &Path,
    dest: &Path,
    cloner: &dyn FileCloner,
    files: &IndexedJobs<'_, '_>,
    groups: &[std::ops::Range<usize>],
    record: &(impl Fn(&Job<'_>, Outcome) + Sync),
) -> Result<Vec<(usize, Stat)>> {
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let first_error: Mutex<Option<RootError>> = Mutex::new(None);
    let found: Mutex<Vec<(usize, Stat)>> = Mutex::new(Vec::with_capacity(files.len()));
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(8)
        .min(groups.len().max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let repo = graft.clone();
            let (next, failed, first_error, found) = (&next, &failed, &first_error, &found);
            scope.spawn(move || {
                let fail = |e: RootError| {
                    failed.store(true, Ordering::Relaxed);
                    let mut slot = first_error
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    slot.get_or_insert(e);
                };
                let mut pipeline = match repo.filter_pipeline(None) {
                    Ok((p, _)) => p,
                    Err(e) => return fail(git_err("loading git filters")(boxed(e))),
                };
                let mut made: Vec<(usize, Stat)> = Vec::new();
                while !failed.load(Ordering::Relaxed) {
                    let Some(range) = groups.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let mut stopped = false;
                    for &(at, job) in &files[range.clone()] {
                        match run_job(&mut pipeline, &repo, cloner, root_workdir, dest, job) {
                            Ok(outcome @ (Outcome::Cloned(stat) | Outcome::Written(stat))) => {
                                record(job, outcome);
                                made.push((at, stat));
                            }
                            Ok(other) => record(job, other),
                            Err(e) => {
                                fail(e);
                                stopped = true;
                                break;
                            }
                        }
                    }
                    if stopped {
                        break;
                    }
                }
                found
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend(made);
            });
        }
    });
    match first_error
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        Some(e) => Err(e),
        None => Ok(found
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)),
    }
}

/// Adds `paths` to the graft's `.git/info/exclude`, so layers (shared
/// dependency trees) never show up as changes or block prune.
///
/// # Errors
///
/// If the exclude file cannot be written.
pub fn exclude_paths(workdir: &Path, paths: &[&Path]) -> Result<()> {
    let dot_git = workdir.join(".git");
    if dot_git.is_file() {
        // A graft registered as a git worktree (ADR 0036).
        if paths.is_empty() {
            return Ok(());
        }
        let graft = gix::open(workdir).map_err(|e| git_err("opening the graft")(boxed(e)))?;
        return crate::worktree::exclude_layers(&graft, graft.git_dir(), paths);
    }
    exclude_paths_in(&dot_git, paths)
}

/// As [`exclude_paths`], for the git directory `git_dir`.
///
/// # Errors
///
/// If the exclude file cannot be written.
pub fn exclude_paths_in(git_dir: &Path, paths: &[&Path]) -> Result<()> {
    use std::io::Write as _;
    if paths.is_empty() {
        return Ok(());
    }
    let file = git_dir.join("info/exclude");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(io_err(dir))?;
    }
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .map_err(io_err(&file))?;
    out.write_all(&layer_exclude_lines(paths))
        .map_err(io_err(&file))
}

/// Adds a top-level file (such as `graft.toml`) to Root's shared
/// `.git/info/exclude`, once, so a file `graft init` writes does not show
/// as untracked in `git status`.
///
/// # Errors
///
/// If the exclude file cannot be read or written.
pub fn exclude_root_file(root: &Repo, name: &Path) -> Result<()> {
    use std::io::Write as _;
    let file = root.repo.common_dir().join("info/exclude");
    let mut line = Vec::from(&b"/"[..]);
    escape_exclude(&mut line, name);
    if let Ok(existing) = std::fs::read(&file)
        && existing
            .split(|&b| b == b'\n')
            .any(|l| l == line.as_slice())
    {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(io_err(dir))?;
    }
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .map_err(io_err(&file))?;
    let mut text = Vec::from(&b"\n# Graft (written by graft init)\n"[..]);
    text.extend_from_slice(&line);
    text.push(b'\n');
    out.write_all(&text).map_err(io_err(&file))
}

fn escape_exclude(out: &mut Vec<u8>, path: &Path) {
    for &b in &graft_core::path_to_bytes(path) {
        if matches!(b, b'*' | b'?' | b'[' | b'\\' | b'!' | b'#' | b' ') {
            out.push(b'\\');
        }
        out.push(b);
    }
}

/// Exclude lines for layer `paths`: a comment, then one anchored, escaped
/// line per path.
pub(crate) fn layer_exclude_lines(paths: &[&Path]) -> Vec<u8> {
    let mut text = Vec::from(&b"\n# Graft layers (shared, see graft.toml)\n"[..]);
    for path in paths {
        // Anchored to the top level, and escaped so names are literal.
        text.push(b'/');
        escape_exclude(&mut text, path);
        text.extend_from_slice(b"/\n");
    }
    text
}

/// How a path differs from the graft's base commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeKind {
    /// Not in the base; present now.
    Added,
    /// In the base and present now, with different contents or mode.
    Modified,
    /// In the base; gone now.
    Deleted,
}

impl ChangeKind {
    /// One-letter code, as in `git status --short`.
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Modified => 'M',
            Self::Deleted => 'D',
        }
    }
}

/// One changed path in a graft.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Change {
    /// Path relative to the graft's top level.
    pub path: PathBuf,
    /// How it changed.
    pub kind: ChangeKind,
}

/// A change with the contents needed to render it as a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// The change.
    pub change: Change,
    /// Git file mode of the current version, or the base version if deleted.
    pub mode: u32,
    /// Git file mode of the base version; `None` if added.
    pub old_mode: Option<u32>,
    /// The base version, in working-tree form (filters applied); `None` if
    /// added.
    pub old: Option<Vec<u8>>,
    /// The current version; `None` if deleted. Symlinks are their target.
    pub new: Option<Vec<u8>>,
}

/// A changed region of a file, in the base's line numbers.
///
/// A range with `end >= start` replaces those base lines. A range with
/// `end + 1 == start` inserts before base line `start`: nothing in the base
/// is replaced, but the gap it sits in is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct LineRange {
    /// First base line the hunk touches (1-based).
    pub start: u32,
    /// Last base line the hunk touches (1-based).
    pub end: u32,
}

impl LineRange {
    /// Whether this range replaces no base line, only inserting between two.
    #[must_use]
    pub const fn inserts(self) -> bool {
        self.end < self.start
    }

    /// Whether two ranges change anything in common, which is when a merge
    /// has to combine them rather than take both.
    ///
    /// An insertion collides with a replaced block only when the block
    /// covers the lines on both sides of its gap, and with another
    /// insertion only when both land in the same gap: edits to neighbouring
    /// lines merge cleanly, and so do an insertion and the line it precedes.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        match (self.inserts(), other.inserts()) {
            (true, true) => self.start == other.start,
            (true, false) => other.start < self.start && other.end >= self.start,
            (false, true) => self.start < other.start && self.end >= other.start,
            (false, false) => self.start <= other.end && other.start <= self.end,
        }
    }
}

/// The base list and status count a graft's changes from (ADR 0040).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveBase {
    /// The newest published commit in HEAD's ancestry, or the recorded base.
    pub commit: CommitId,
    /// The reference that published `commit` (a remote-tracking branch
    /// such as `origin/main`, or a branch of Root as `main in Root`), if it
    /// is not the recorded base.
    pub published_on: Option<String>,
}

impl EffectiveBase {
    /// The recorded base itself, published by no reference.
    #[must_use]
    pub fn recorded(commit: &CommitId) -> Self {
        Self {
            commit: commit.clone(),
            published_on: None,
        }
    }
}

/// Where a graft's HEAD is: the branch it is on and the commit it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// The full ref name HEAD points at, e.g. `refs/heads/graft/auth`;
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// The commit HEAD resolves to; `None` when its branch is unborn.
    pub commit: Option<CommitId>,
}

/// A commit in a graft that Root's object store does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unintegrated {
    /// The ref pointing at it (`HEAD` or `refs/heads/...`).
    pub reference: String,
    /// The commit.
    pub commit: CommitId,
    /// Whether Root's object store has it, on no ref but the graft's own
    /// (a graft registered as a git worktree, ADR 0036); otherwise Root
    /// does not have it at all.
    pub in_root: bool,
}

/// An existing graft's git repository.
pub struct GraftRepo {
    repo: gix::Repository,
    workdir: PathBuf,
}

impl std::fmt::Debug for GraftRepo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraftRepo")
            .field("workdir", &self.workdir)
            .finish_non_exhaustive()
    }
}

impl GraftRepo {
    /// Opens the graft whose working tree is `workdir` (no upward search).
    ///
    /// # Errors
    ///
    /// If `workdir` is not a graft's working tree.
    pub fn open(workdir: &Path) -> Result<Self> {
        let repo = gix::open(workdir).map_err(|e| git_err("opening the graft")(boxed(e)))?;
        Ok(Self {
            repo,
            workdir: workdir.to_owned(),
        })
    }

    /// The graft's working tree.
    #[must_use]
    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// Where the graft's HEAD is: its branch (unless detached) and commit
    /// (unless unborn).
    ///
    /// # Errors
    ///
    /// Git reference errors.
    pub fn head(&self) -> Result<Head> {
        let head = self
            .repo
            .head()
            .map_err(|e| git_err("reading graft HEAD")(boxed(e)))?;
        Ok(Head {
            branch: head.referent_name().map(|n| n.as_bstr().to_string()),
            commit: head
                .id()
                .map(gix::Id::detach)
                .map(to_commit_id)
                .transpose()?,
        })
    }

    /// The graft's name if it is registered as a git worktree of Root
    /// (ADR 0036), read from its worktree id `graft-<name>`.
    #[must_use]
    pub fn registered_name(&self) -> Option<GraftName> {
        if self.repo.git_dir() == self.repo.common_dir() {
            return None;
        }
        self.repo
            .git_dir()
            .file_name()?
            .to_str()?
            .strip_prefix("graft-")?
            .parse()
            .ok()
    }

    fn tree_of(&self, commit: &CommitId) -> Result<gix::ObjectId> {
        Ok(self
            .repo
            .find_commit(oid(commit)?)
            .map_err(|e| git_err("reading the base commit")(boxed(e)))?
            .tree_id()
            .map_err(|e| git_err("reading the base tree")(boxed(e)))?
            .detach())
    }

    /// Paths reported by a status against `tree` (or HEAD), including
    /// untracked, non-ignored files.
    fn status_paths(&self, tree: Option<gix::ObjectId>) -> Result<HashSet<BString>> {
        let mut platform = self
            .repo
            .status(gix::progress::Discard)
            .map_err(|e| git_err("starting a status")(boxed(e)))?
            .untracked_files(gix::status::UntrackedFiles::Files)
            .index_worktree_submodules(None)
            .index_worktree_rewrites(None)
            .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled);
        if let Some(tree) = tree {
            platform = platform.head_tree(tree);
        }
        let iter = platform
            .into_iter(Vec::new())
            .map_err(|e| git_err("running a status")(boxed(e)))?;
        let mut paths = HashSet::new();
        for item in iter {
            let item = item.map_err(|e| git_err("running a status")(boxed(e)))?;
            paths.insert(item.location().to_owned());
        }
        Ok(paths)
    }

    /// The published part of HEAD's ancestry, without changing the recorded base.
    ///
    /// Root's published branches and the graft's
    /// remote-tracking refs are publication points. Incomparable maximal bases
    /// are resolved by breadth-first distance from HEAD.
    ///
    /// # Errors
    ///
    /// Git reference or history traversal errors.
    pub fn effective_base(&self, root: &Repo, recorded: &CommitId) -> Result<EffectiveBase> {
        let head = self
            .repo
            .head()
            .map_err(|e| git_err("reading graft HEAD")(boxed(e)))?;
        let Some(head) = head.id().map(gix::Id::detach) else {
            return Ok(EffectiveBase::recorded(recorded));
        };
        let recorded_id = oid(recorded)?;
        let merge = |a, b| {
            self.repo
                .merge_base(a, b)
                .map(|id| id.map(gix::Id::detach))
                .map_err(|e| git_err("finding published ancestry")(boxed(e)))
        };
        if merge(head, recorded_id)? != Some(recorded_id) {
            return Ok(EffectiveBase::recorded(recorded));
        }
        let common = self.repo.common_dir();
        let root_common = root.repo.common_dir();
        let shared = common.canonicalize().map_err(io_err(common))?
            == root_common.canonicalize().map_err(io_err(root_common))?;
        let own = if shared {
            self.registered_name()
                .map(|name| crate::worktree::live_ref(&name))
        } else {
            None
        };
        let checked_out = if shared {
            self.branches_checked_out_elsewhere(root)?
        } else {
            HashSet::new()
        };
        let mut candidates: HashMap<gix::ObjectId, String> = HashMap::new();
        for (repo, prefix) in [(&self.repo, "refs/remotes/"), (&root.repo, "refs/heads/")] {
            let refs = repo
                .references()
                .map_err(|e| git_err("listing published refs")(boxed(e)))?;
            let refs = refs
                .all()
                .map_err(|e| git_err("listing published refs")(boxed(e)))?;
            for reference in refs {
                let mut reference = reference
                    .map_err(|e| git_err("reading published ref")(Box::from(e.to_string())))?;
                if !reference.name().as_bstr().starts_with(prefix.as_bytes())
                    || (shared
                        && prefix == "refs/heads/"
                        && !checked_out.contains(reference.name().as_bstr().as_ref() as &[u8]))
                    || (prefix == "refs/heads/"
                        && own
                            .as_ref()
                            .is_some_and(|name| name.as_bytes() == reference.name().as_bstr()))
                {
                    continue;
                }
                let Ok(tip) = reference.peel_to_commit() else {
                    continue;
                };
                let tip = tip.id;
                if let Some(base) = merge(head, tip)?
                    && merge(base, recorded_id)? == Some(recorded_id)
                {
                    let short = publication_name(reference.name().as_bstr(), prefix);
                    let seen = candidates.entry(base).or_insert_with(|| short.clone());
                    if short < *seen {
                        *seen = short;
                    }
                }
            }
        }
        let mut maximal: HashSet<_> = candidates.keys().copied().collect();
        for a in candidates.keys() {
            for b in candidates.keys() {
                if a != b && merge(*a, *b)? == Some(*a) {
                    maximal.remove(a);
                    break;
                }
            }
        }
        if maximal.is_empty() {
            return Ok(EffectiveBase::recorded(recorded));
        }
        let walk = self
            .repo
            .rev_walk([head])
            .all()
            .map_err(|e| git_err("walking graft ancestry")(boxed(e)))?;
        for item in walk {
            let item = item.map_err(|e| git_err("walking graft ancestry")(boxed(e)))?;
            if maximal.contains(&item.id) {
                let commit = to_commit_id(item.id)?;
                if commit == *recorded {
                    return Ok(EffectiveBase::recorded(recorded));
                }
                return Ok(EffectiveBase {
                    commit,
                    published_on: candidates.remove(&item.id),
                });
            }
        }
        Ok(EffectiveBase::recorded(recorded))
    }

    /// Counts the commits in HEAD's ancestry that are not in `base`'s.
    ///
    /// # Errors
    ///
    /// Git reference or history traversal errors.
    pub fn commits_since(&self, base: &CommitId) -> Result<usize> {
        let head = self
            .repo
            .head()
            .map_err(|e| git_err("reading graft HEAD")(boxed(e)))?;
        let Some(head) = head.id().map(gix::Id::detach) else {
            return Ok(0);
        };
        let walk = self
            .repo
            .rev_walk([head])
            .with_hidden([oid(base)?])
            .all()
            .map_err(|e| git_err("walking graft ancestry")(boxed(e)))?;
        let mut count = 0;
        for item in walk {
            item.map_err(|e| git_err("walking graft ancestry")(boxed(e)))?;
            count += 1;
        }
        Ok(count)
    }

    fn branches_checked_out_elsewhere(&self, root: &Repo) -> Result<HashSet<Vec<u8>>> {
        let mut branches = HashSet::new();
        let private_dir = self.repo.git_dir();
        let private_dir = private_dir.canonicalize().map_err(io_err(private_dir))?;
        let worktrees = root
            .repo
            .worktrees_including_main()
            .map_err(|e| git_err("listing publication worktrees")(boxed(e)))?;
        for repo in worktrees {
            let repo = repo.map_err(|e| git_err("opening publication worktree")(boxed(e)))?;
            let dir = repo.git_dir();
            if dir.canonicalize().map_err(io_err(dir))? == private_dir {
                continue;
            }
            let head = repo
                .head()
                .map_err(|e| git_err("reading publication HEAD")(boxed(e)))?;
            if let Some(name) = head.referent_name() {
                branches.insert(name.as_bstr().to_vec());
            }
        }
        Ok(branches)
    }

    /// Counts paths changed between the base tree and HEAD, without renames.
    ///
    /// # Errors
    ///
    /// Git object or tree traversal errors.
    pub fn committed_paths(&self, base: &CommitId) -> Result<usize> {
        if self
            .repo
            .head()
            .map_err(|e| git_err("reading graft HEAD")(boxed(e)))?
            .is_unborn()
        {
            return Ok(0);
        }
        let old = self
            .repo
            .find_tree(self.tree_of(base)?)
            .map_err(|e| git_err("reading base tree")(boxed(e)))?;
        let new = self
            .repo
            .head_tree()
            .map_err(|e| git_err("reading HEAD tree")(boxed(e)))?;
        let mut count = 0;
        old.changes()
            .map_err(|e| git_err("starting committed diff")(boxed(e)))?
            .options(|o| {
                o.track_rewrites(None);
            })
            .for_each_to_obtain_tree(&new, |change| {
                if !change.entry_mode().is_tree() {
                    count += 1;
                }
                Ok(std::ops::ControlFlow::Continue(()))
            })
            .map_err(|e| git_err("comparing committed trees")(boxed(e)))?;
        Ok(count)
    }

    /// Every path whose working-tree state differs from HEAD: modified,
    /// deleted and untracked (non-ignored) files, compared by stat data and
    /// hashed only where it differs.
    ///
    /// This is the same comparison `git add -A` makes, minus its racy-git
    /// conservatism: git rehashes every entry whose mtime falls in the same
    /// whole second as the index it just wrote, which is every file of a
    /// checkout that was written a moment ago.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn changed_paths(&self) -> Result<Vec<PathBuf>> {
        let index = self
            .repo
            .index_or_empty()
            .map_err(|e| git_err("reading the graft index")(boxed(e)))?;
        let mut paths = HashSet::new();
        for path in self.status_paths(None)? {
            let rela = rel_to_path(path.as_bstr())?;
            // The status also lists what the index already holds against
            // HEAD. A path that is in neither the index nor the working tree
            // is such an entry, already staged, and staging it again would
            // fail on a pathspec that matches nothing.
            if std::fs::symlink_metadata(self.workdir.join(&rela)).is_ok()
                || index.entry_by_path(path.as_bstr()).is_some()
            {
                paths.insert(rela);
            }
        }
        let mut paths: Vec<PathBuf> = paths.into_iter().collect();
        paths.sort();
        Ok(paths)
    }

    /// [`GraftRepo::changed_paths`] plus every tracked path whose inode
    /// changed since `before` was taken.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn changed_paths_after(&self, before: Option<&ChangeTimes>) -> Result<Vec<PathBuf>> {
        let mut paths = self.changed_paths()?;
        if let Some(before) = before {
            let mut seen: HashSet<PathBuf> = paths.iter().cloned().collect();
            for path in self.touched_since(before)? {
                if seen.insert(path.clone()) {
                    paths.push(path);
                }
            }
            paths.sort();
        }
        Ok(paths)
    }

    /// Every tracked path whose inode changed since `before` was taken, which
    /// no process can set back.
    ///
    /// The stat comparisons in this crate see what the index recorded, and an
    /// entry's `ctime` there is filled from the file's birth time: a process
    /// that rewrites a file to the same length and puts its modification time
    /// back leaves size, mtime and birth time as they were, so it reads as
    /// clean. The form a gate's edit can take is exactly that (a generated
    /// file rewritten in place with `touch -r`), so a caller that knows writes
    /// it must not miss happened after a point takes
    /// [`GraftRepo::change_times`] there and asks here. Nothing about the
    /// caller's clock enters the comparison.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn touched_since(&self, before: &ChangeTimes) -> Result<Vec<PathBuf>> {
        let index = self
            .repo
            .index_or_empty()
            .map_err(|e| git_err("reading the graft index")(boxed(e)))?;
        let mut paths = Vec::new();
        for (path, ()) in index.entries_with_paths_by_filter_map(|_, _| Some(())) {
            let rela = rel_to_path(path)?;
            // A tracked file that cannot be stat'd is a deletion, which the
            // caller's own comparison reports.
            let Ok(meta) = std::fs::symlink_metadata(self.workdir.join(&rela)) else {
                continue;
            };
            if before.0.get(&rela) != Some(&changed_at(&meta)) {
                paths.push(rela);
            }
        }
        paths.sort();
        Ok(paths)
    }

    /// The inode change time of every tracked path, for [`changed_paths_after`]
    /// to compare against once something has run in the checkout.
    ///
    /// [`changed_paths_after`]: GraftRepo::changed_paths_after
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn change_times(&self) -> Result<ChangeTimes> {
        let index = self
            .repo
            .index_or_empty()
            .map_err(|e| git_err("reading the graft index")(boxed(e)))?;
        let mut times = HashMap::new();
        for (path, ()) in index.entries_with_paths_by_filter_map(|_, _| Some(())) {
            let rela = rel_to_path(path)?;
            if let Ok(meta) = std::fs::symlink_metadata(self.workdir.join(&rela)) {
                times.insert(rela, changed_at(&meta));
            }
        }
        Ok(ChangeTimes(times))
    }

    /// Every path that differs between `base` and the working tree,
    /// whether committed in the graft or not. Ignored files are excluded.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn changes_since(&self, base: &CommitId) -> Result<Vec<Change>> {
        let tree_id = self.tree_of(base)?;
        let tree = self
            .repo
            .find_tree(tree_id)
            .map_err(|e| git_err("reading the base tree")(boxed(e)))?;
        let mut changes = Vec::new();
        for rela in self.status_paths(Some(tree_id))? {
            let path = rel_to_path(rela.as_bstr())?;
            let in_base = tree
                .lookup_entry_by_path(&path)
                .map_err(|e| git_err("reading the base tree")(boxed(e)))?
                .is_some_and(|e| !e.mode().is_tree());
            let in_worktree = std::fs::symlink_metadata(self.workdir.join(&path)).is_ok();
            let kind = match (in_base, in_worktree) {
                (false, true) => ChangeKind::Added,
                (true, true) => ChangeKind::Modified,
                (true, false) => ChangeKind::Deleted,
                (false, false) => continue,
            };
            changes.push(Change { path, kind });
        }
        changes.sort();
        Ok(changes)
    }

    /// Which of `paths` (untracked, relative) git would hide as ignored:
    /// matched by `.gitignore` files in the working tree, `info/exclude` or
    /// the global excludes file, directly or through a parent directory.
    ///
    /// # Errors
    ///
    /// If the index or ignore rules cannot be read.
    pub fn ignored(&self, paths: &[PathBuf]) -> Result<HashSet<PathBuf>> {
        let index = self
            .repo
            .index_or_empty()
            .map_err(|e| git_err("reading the graft index")(boxed(e)))?;
        let mut stack = self
            .repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(|e| git_err("loading ignore rules")(boxed(e)))?;
        let mut out = HashSet::new();
        for path in paths {
            let mut excluded = false;
            let mut prefix = PathBuf::new();
            let comps: Vec<_> = path.components().collect();
            for (i, c) in comps.iter().enumerate() {
                prefix.push(c);
                let mode = (i + 1 < comps.len()).then_some(Mode::DIR);
                let platform = stack
                    .at_path(&prefix, mode)
                    .map_err(|e| git_err("matching ignore rules")(boxed(e)))?;
                if platform.is_excluded() {
                    excluded = true;
                    break;
                }
            }
            if excluded {
                out.insert(path.clone());
            }
        }
        Ok(out)
    }

    /// Paths with changes not committed in the graft: staged, unstaged or
    /// untracked (ignored files excluded).
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn uncommitted_paths(&self) -> Result<Vec<PathBuf>> {
        let mut paths = self
            .status_paths(None)?
            .iter()
            .map(|p| rel_to_path(p.as_bstr()))
            .collect::<Result<Vec<_>>>()?;
        paths.sort();
        Ok(paths)
    }

    /// Commits reachable from the graft's HEAD or local branches that Root's
    /// object store does not contain, so pruning would lose them.
    ///
    /// # Errors
    ///
    /// Git errors.
    pub fn unintegrated(&self, root: &Repo) -> Result<Vec<Unintegrated>> {
        if let Some(name) = self.registered_name() {
            // Its commits are in Root's object store: what pruning would
            // lose is what only its own branch (or HEAD) holds.
            let own = crate::worktree::live_ref(&name);
            let mut tips = Vec::new();
            // The branch first, so a HEAD on it is reported by its name.
            if let Ok(Some(mut r)) = self.repo.try_find_reference(own.as_str())
                && let Ok(id) = r.peel_to_id()
            {
                tips.push((own.clone(), id.detach()));
            }
            if let Ok(head) = self.repo.head_id() {
                tips.push(("HEAD".to_owned(), head.detach()));
            }
            return crate::worktree::only_on(&self.repo, &tips, &own);
        }
        let mut tips: Vec<(String, gix::ObjectId)> = Vec::new();
        if let Ok(head) = self.repo.head_id() {
            tips.push(("HEAD".to_owned(), head.detach()));
        }
        let refs = self
            .repo
            .references()
            .map_err(|e| git_err("listing graft branches")(boxed(e)))?;
        let branches = refs
            .local_branches()
            .map_err(|e| git_err("listing graft branches")(boxed(e)))?;
        for branch in branches {
            let mut branch =
                branch.map_err(|e| git_err("reading a graft branch")(Box::from(e.to_string())))?;
            let name = branch.name().as_bstr().to_string();
            if let Ok(id) = branch.peel_to_id() {
                tips.push((name, id.detach()));
            }
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (reference, id) in tips {
            let commit = to_commit_id(id)?;
            if seen.insert(commit.clone()) && !root.has_commit(&commit) {
                out.push(Unintegrated {
                    reference,
                    commit,
                    in_root: false,
                });
            }
        }
        Ok(out)
    }

    /// [`GraftRepo::changes_since`] with old and new contents, for diffs.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn diff_since(&self, base: &CommitId) -> Result<Vec<FileDiff>> {
        let changes = self.changes_since(base)?;
        self.diff_of(base, changes)
    }

    /// `changes` (from [`GraftRepo::changes_since`], possibly filtered)
    /// with old and new contents.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn diff_of(&self, base: &CommitId, changes: Vec<Change>) -> Result<Vec<FileDiff>> {
        let tree = self
            .repo
            .find_tree(self.tree_of(base)?)
            .map_err(|e| git_err("reading the base tree")(boxed(e)))?;
        let (mut pipeline, _) = self
            .repo
            .filter_pipeline(None)
            .map_err(|e| git_err("loading git filters")(boxed(e)))?;
        let mut out = Vec::with_capacity(changes.len());
        for change in changes {
            let entry = tree
                .lookup_entry_by_path(&change.path)
                .map_err(|e| git_err("reading the base tree")(boxed(e)))?;
            let mode = if change.kind == ChangeKind::Deleted {
                entry
                    .as_ref()
                    .map_or(0o100_644, |entry| u32::from(entry.mode().value()))
            } else {
                let path = self.workdir.join(&change.path);
                let meta = std::fs::symlink_metadata(&path).map_err(io_err(&path))?;
                if meta.file_type().is_symlink() {
                    0o120_000
                } else if meta.permissions().mode() & 0o100 != 0 {
                    0o100_755
                } else {
                    0o100_644
                }
            };
            let old_mode = entry.as_ref().map(|entry| u32::from(entry.mode().value()));
            let old = if change.kind == ChangeKind::Added {
                None
            } else {
                match entry {
                    Some(entry) if !entry.mode().is_commit() => {
                        let blob = self
                            .repo
                            .find_blob(entry.object_id())
                            .map_err(|e| git_err("reading a blob")(boxed(e)))?;
                        if old_mode == Some(0o120_000) {
                            Some(blob.data.clone())
                        } else {
                            let rela = gix::path::into_bstr(&change.path)
                                .map_err(|e| git_err("converting a path")(boxed(e)))?;
                            let mut converted = pipeline
                                .convert_to_worktree(
                                    &blob.data,
                                    rela.as_ref(),
                                    ToWorktreeOptions::default(),
                                )
                                .map_err(|e| git_err("applying git filters")(boxed(e)))?;
                            let mut data = Vec::new();
                            converted
                                .read_to_end(&mut data)
                                .map_err(io_err(&change.path))?;
                            Some(data)
                        }
                    }
                    _ => Some(Vec::new()),
                }
            };
            let new = match change.kind {
                ChangeKind::Deleted => None,
                _ => Some(read_worktree(&self.workdir.join(&change.path))?),
            };
            out.push(FileDiff {
                change,
                mode,
                old_mode,
                old,
                new,
            });
        }
        Ok(out)
    }
}

fn read_worktree(path: &Path) -> Result<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).map_err(io_err(path))?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).map_err(io_err(path))?;
        return Ok(graft_core::path_to_bytes(&target));
    }
    if meta.is_dir() {
        return Ok(Vec::new());
    }
    std::fs::read(path).map_err(io_err(path))
}

/// Collects a unified diff's hunks as the text git prints.
struct DiffText(String);

impl ConsumeHunk for DiffText {
    type Out = Self;

    fn consume_hunk(
        &mut self,
        mut header: HunkHeader,
        lines: &[(DiffLineKind, &[u8])],
    ) -> std::io::Result<()> {
        if header.before_hunk_len == 0 {
            header.before_hunk_start = header.before_hunk_start.saturating_sub(1);
        }
        if header.after_hunk_len == 0 {
            header.after_hunk_start = header.after_hunk_start.saturating_sub(1);
        }
        writeln!(self.0, "{header}").map_err(std::io::Error::other)?;
        for (kind, content) in lines {
            self.0.push(match kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Add => '+',
                DiffLineKind::Remove => '-',
            });
            self.0.push_str(&String::from_utf8_lossy(content));
            if !content.ends_with(b"\n") {
                self.0.push_str("\n\\ No newline at end of file\n");
            }
        }
        Ok(())
    }

    fn finish(self) -> Self::Out {
        self
    }
}

/// Collects each hunk's base-side line range, with no context lines, so one
/// range is one run of consecutive changed lines.
struct HunkRanges(Vec<LineRange>);

impl ConsumeHunk for HunkRanges {
    type Out = Self;

    fn consume_hunk(
        &mut self,
        header: HunkHeader,
        _lines: &[(DiffLineKind, &[u8])],
    ) -> std::io::Result<()> {
        self.0.push(line_range(&header));
        Ok(())
    }

    fn finish(self) -> Self::Out {
        self
    }
}

/// A hunk's base lines. `before_hunk_start` is the first line of the hunk,
/// or the line before the gap an insertion goes into, so an insertion comes
/// out as a range with `end + 1 == start`.
fn line_range(header: &HunkHeader) -> LineRange {
    LineRange {
        start: header.before_hunk_start,
        end: header
            .before_hunk_start
            .saturating_add(header.before_hunk_len)
            .saturating_sub(1),
    }
}

/// `old` and `new` as a gix diff, ready to be consumed as hunks.
fn blob_diff<'a>(old: &'a [u8], new: &'a [u8]) -> (Diff, InternedInput<&'a [u8]>) {
    let input = InternedInput::new(old, new);
    let mut d = Diff::compute(Algorithm::Histogram, &input);
    d.postprocess_lines(&input);
    (d, input)
}

/// The base-side lines a change from `old` to `new` rewrites: one
/// [`LineRange`] per run of consecutive changed lines, the same runs
/// `graft diff` prints as hunks, without its context lines. `None` for a
/// binary file, where lines mean nothing.
#[must_use]
pub fn changed_line_ranges(old: Option<&[u8]>, new: Option<&[u8]>) -> Option<Vec<LineRange>> {
    let old = old.unwrap_or_default();
    let new = new.unwrap_or_default();
    if is_binary(old) || is_binary(new) {
        return None;
    }
    let (diff, input) = blob_diff(old, new);
    let sink = HunkRanges(Vec::new());
    match UnifiedDiff::new(&diff, &input, sink, ContextSize::symmetrical(0)).consume() {
        Ok(HunkRanges(ranges)) => Some(ranges),
        Err(_) => None,
    }
}

/// Renders a [`FileDiff`] in git's unified diff format.
#[must_use]
pub fn unified_diff(diff: &FileDiff) -> String {
    let path = diff.change.path.display();
    let mut out = format!("diff --git a/{path} b/{path}\n");
    match diff.change.kind {
        ChangeKind::Added => {
            let _ = writeln!(out, "new file mode {:o}", diff.mode);
        }
        ChangeKind::Deleted => {
            let _ = writeln!(out, "deleted file mode {:o}", diff.mode);
        }
        ChangeKind::Modified => {}
    }
    out.push_str(&diff_body(
        &diff.change.path,
        diff.old.as_deref(),
        diff.new.as_deref(),
    ));
    out
}

/// Renders `old` → `new` for `path` as [`unified_diff`] does, from contents
/// alone: for callers that hold a change but not its file modes. `None`
/// means the side does not exist, which renders as `/dev/null`.
#[must_use]
pub fn unified_diff_of(path: &Path, old: Option<&[u8]>, new: Option<&[u8]>) -> String {
    let shown = path.display();
    let mut out = format!("diff --git a/{shown} b/{shown}\n");
    out.push_str(&diff_body(path, old, new));
    out
}

/// [`unified_diff`]'s `---`/`+++` lines and hunks, without the header or
/// mode lines.
fn diff_body(path: &Path, old: Option<&[u8]>, new: Option<&[u8]>) -> String {
    let shown = path.display();
    let mut out = String::new();
    let (old_bytes, new_bytes) = (old.unwrap_or_default(), new.unwrap_or_default());
    if old_bytes.is_empty() && new_bytes.is_empty() {
        return out;
    }
    let (a, b) = (
        if old.is_some() {
            format!("a/{shown}")
        } else {
            "/dev/null".to_owned()
        },
        if new.is_some() {
            format!("b/{shown}")
        } else {
            "/dev/null".to_owned()
        },
    );
    if is_binary(old_bytes) || is_binary(new_bytes) {
        let _ = writeln!(out, "Binary files {a} and {b} differ");
        return out;
    }
    let _ = write!(out, "--- {a}\n+++ {b}\n");
    let (diff, input) = blob_diff(old_bytes, new_bytes);
    let sink = DiffText(String::new());
    match UnifiedDiff::new(&diff, &input, sink, ContextSize::symmetrical(3)).consume() {
        Ok(DiffText(hunks)) => out.push_str(&hunks),
        Err(e) => {
            let _ = writeln!(out, "(cannot render diff: {e})");
        }
    }
    out
}

/// Lines added and removed by `diff`, as `git diff --stat` counts them;
/// `None` for a binary file.
#[must_use]
pub fn diff_stat(diff: &FileDiff) -> Option<(u32, u32)> {
    use gix::diff::blob::{Algorithm, Diff, InternedInput};

    let old = diff.old.as_deref().unwrap_or_default();
    let new = diff.new.as_deref().unwrap_or_default();
    if is_binary(old) || is_binary(new) {
        return None;
    }
    let input = InternedInput::new(old, new);
    let mut d = Diff::compute(Algorithm::Histogram, &input);
    d.postprocess_lines(&input);
    Some((d.count_additions(), d.count_removals()))
}

/// Whether `data` looks binary to git: a NUL in its first 8000 bytes.
fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}

/// Creates the git directory of a virtual graft at `git_dir` (ADR 0008): the
/// same minimal repository as a reflink graft's, plus an index of `base`
/// whose stat data matches what the mount reports (committer time, blob
/// size), so `git status` does not have to read every file. Inode numbers
/// are allocated lazily by the mount, so only mtime and size are compared
/// (`core.checkStat = minimal`). `layers` are excluded from git.
///
/// # Errors
///
/// Git and I/O errors; `git_dir` may be partially written.
pub fn init_virtual_git(
    root: &Repo,
    git_dir: &Path,
    branch: &str,
    base: &CommitId,
    layers: &[&Path],
) -> Result<()> {
    std::fs::create_dir_all(git_dir).map_err(io_err(git_dir))?;
    init_git_dir_at(root, git_dir, branch, base)?;
    let config = git_dir.join("config");
    let mut text = std::fs::read(&config).map_err(io_err(&config))?;
    text.extend_from_slice(b"[core]\n\tcheckStat = minimal\n\ttrustctime = false\n");
    std::fs::write(&config, text).map_err(io_err(&config))?;
    exclude_paths_in(git_dir, layers)?;

    let repo =
        gix::open(git_dir).map_err(|e| git_err("opening the graft's git directory")(boxed(e)))?;
    let mut index = virtual_index(&repo, base)?;
    index.set_path(repo.index_path());
    index
        .write(gix::index::write::Options::default())
        .map_err(|e| git_err("writing the graft index")(boxed(e)))?;
    Ok(())
}

/// The index of `base` for a virtual graft, with the stat data the mount
/// reports (committer time, blob size) and a cache tree. Its path is
/// whatever `repo` would use; callers set it before writing.
pub(crate) fn virtual_index(repo: &gix::Repository, base: &CommitId) -> Result<gix::index::File> {
    let commit = repo
        .find_commit(oid(base)?)
        .map_err(|e| git_err("reading the base commit")(boxed(e)))?;
    let secs = commit
        .time()
        .map_err(|e| git_err("reading the commit time")(boxed(e)))?
        .seconds;
    let secs = u32::try_from(secs).unwrap_or(0);
    let tree = commit
        .tree_id()
        .map_err(|e| git_err("reading the base tree")(boxed(e)))?
        .detach();
    let mut index = repo
        .index_from_tree(&tree)
        .map_err(|e| git_err("building the graft index")(boxed(e)))?;
    for entry in index.entries_mut() {
        if entry.mode == Mode::COMMIT {
            continue;
        }
        let size = repo
            .find_header(entry.id)
            .map_err(|e| git_err("reading an object header")(boxed(e)))?
            .size();
        entry.stat = Stat {
            mtime: gix::index::entry::stat::Time { secs, nsecs: 0 },
            ctime: gix::index::entry::stat::Time { secs, nsecs: 0 },
            size: u32::try_from(size).unwrap_or(u32::MAX),
            ..Stat::default()
        };
    }
    with_cache_tree(repo, &index, tree)
}

/// The cache tree (git's `TREE` index extension) for `tree`: for every
/// directory, its tree id and how many index entries it holds. Without it,
/// `git status` and `git diff --cached` compare the whole index with HEAD's
/// tree on every run; with it, they skip every unchanged directory (ADR
/// 0012). Valid only for an index built from `tree` with no entry added,
/// removed or changed since, which is how both callers use it.
fn cache_tree(repo: &gix::Repository, tree: gix::ObjectId) -> Result<gix::index::extension::Tree> {
    fn build(
        repo: &gix::Repository,
        id: gix::ObjectId,
        name: &[u8],
    ) -> Result<gix::index::extension::Tree> {
        let tree = repo
            .find_tree(id)
            .map_err(|e| git_err("reading a tree for the cache tree")(boxed(e)))?;
        let mut entries = 0u32;
        let mut children = Vec::new();
        for entry in tree.iter() {
            let entry = entry.map_err(|e| git_err("decoding a tree entry")(boxed(e)))?;
            if entry.mode().is_tree() {
                let child = build(repo, entry.object_id(), entry.filename())?;
                entries = entries.saturating_add(child.num_entries.unwrap_or(0));
                children.push(child);
            } else {
                entries = entries.saturating_add(1);
            }
        }
        // Plain byte order, as the extension requires (not git's tree
        // order, which sorts a directory `a` as `a/`).
        children.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(gix::index::extension::Tree {
            name: name.into(),
            id,
            num_entries: Some(entries),
            children,
        })
    }
    build(repo, tree, b"")
}

/// `index` with the cache tree of `tree` (see [`cache_tree`]), checked
/// against the object store and the index's own entry count before use.
/// gix-index cannot attach the extension to an index directly, so the
/// index is serialised with it and decoded again.
fn with_cache_tree(
    repo: &gix::Repository,
    index: &gix::index::File,
    tree: gix::ObjectId,
) -> Result<gix::index::File> {
    let cache = checked_cache_tree(repo, index, tree)?;
    let kind = index.object_hash();
    let mut bytes = Vec::new();
    // `State::write_to`, not `File::write_to`: the checksum is added below,
    // after the extension.
    gix::index::State::write_to(
        index,
        &mut bytes,
        gix::index::write::Options {
            extensions: gix::index::write::Extensions::None,
            ..Default::default()
        },
    )
    .map_err(|e| git_err("serialising the graft index")(boxed(e)))?;
    cache
        .write_to(&mut bytes)
        .map_err(|e| git_err("serialising the cache tree")(boxed(e)))?;
    let mut hasher = gix::hash::hasher(kind);
    hasher.update(&bytes);
    let checksum = hasher
        .try_finalize()
        .map_err(|e| git_err("hashing the graft index")(boxed(e)))?;
    bytes.extend_from_slice(checksum.as_bytes());
    let (state, _) = gix::index::State::from_bytes(
        &bytes,
        index.timestamp(),
        kind,
        gix::index::decode::Options::default(),
    )
    .map_err(|e| git_err("decoding the graft index")(boxed(e)))?;
    if state.tree().is_none() || state.entries().len() != index.entries().len() {
        return Err(git_err("building the cache tree")(
            "the re-decoded index lost its cache tree or entries".into(),
        ));
    }
    Ok(gix::index::File::from_state(state, index.path().to_owned()))
}

/// Writes `index` to its own path with the cache tree of `tree` attached,
/// in one pass.
///
/// The same bytes [`with_cache_tree`] builds, streamed into the index lock
/// file through a hasher instead of into a buffer and back out of a decode.
/// A checkout has no use for the decoded `File` (nothing else changes the
/// index afterwards), so the second copy of every entry - the largest single
/// allocation of a large graft's creation - is not needed there.
fn write_index_with_cache_tree(
    repo: &gix::Repository,
    index: &gix::index::File,
    tree: gix::ObjectId,
) -> Result<()> {
    let cache = checked_cache_tree(repo, index, tree)?;
    let path = index.path();
    let lock = gix::lock::File::acquire_to_update_resource(
        path,
        gix::lock::acquire::Fail::Immediately,
        None,
        0,
    )
    .map_err(|e| git_err("locking the graft index")(boxed(e)))?;
    let mut out = HashingWriter {
        inner: std::io::BufWriter::with_capacity(64 * 1024, lock),
        hasher: gix::hash::hasher(index.object_hash()),
    };
    gix::index::State::write_to(
        index,
        &mut out,
        gix::index::write::Options {
            extensions: gix::index::write::Extensions::None,
            ..Default::default()
        },
    )
    .map_err(|e| git_err("serialising the graft index")(boxed(e)))?;
    cache
        .write_to(&mut out)
        .map_err(|e| git_err("serialising the cache tree")(boxed(e)))?;
    let (mut out, checksum) = out
        .into_parts()
        .map_err(|e| git_err("hashing the graft index")(boxed(e)))?;
    std::io::Write::write_all(&mut out, checksum.as_bytes()).map_err(io_err(path))?;
    std::io::Write::flush(&mut out).map_err(io_err(path))?;
    out.into_inner()
        .map_err(|e| git_err("flushing the graft index")(format!("{}", e.error()).into()))?
        .commit()
        .map_err(|e| git_err("committing the graft index")(format!("{e}").into()))?;
    Ok(())
}

/// The cache tree of `tree`, checked against the object store and `index`.
fn checked_cache_tree(
    repo: &gix::Repository,
    index: &gix::index::File,
    tree: gix::ObjectId,
) -> Result<gix::index::extension::Tree> {
    let cache = cache_tree(repo, tree)?;
    cache
        .verify(true, &repo.objects)
        .map_err(|e| git_err("verifying the cache tree")(boxed(e)))?;
    if cache.num_entries != u32::try_from(index.entries().len()).ok() {
        return Err(git_err("building the cache tree")(
            format!(
                "it counts {:?} entries but the index has {}",
                cache.num_entries,
                index.entries().len()
            )
            .into(),
        ));
    }
    Ok(cache)
}

/// Writes through to `inner` while hashing what it is given, so the index
/// file's trailing checksum is produced without holding the serialised
/// index in memory.
struct HashingWriter<W> {
    inner: W,
    hasher: gix::hash::Hasher,
}

impl<W: std::io::Write> HashingWriter<W> {
    /// The inner writer, with buffered bytes flushed, and the hash of
    /// everything written through it.
    fn into_parts(mut self) -> Result<(W, gix::ObjectId)> {
        self.inner
            .flush()
            .map_err(|e| git_err("flushing a graft's index")(boxed(e)))?;
        let checksum = self
            .hasher
            .try_finalize()
            .map_err(|e| git_err("hashing the graft index")(boxed(e)))?;
        Ok((self.inner, checksum))
    }
}

impl<W: std::io::Write> std::io::Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // Hash what the sink accepted, not what it was offered: the hash
        // must cover the file exactly.
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jobs for `paths` that clone nothing, so grouping can be tested
    /// without a repository. The paths are the test's own strings: in a real
    /// plan they are borrowed from the index the same way.
    fn jobs<'a>(paths: &'a [&'a str]) -> Vec<Job<'a>> {
        paths
            .iter()
            .map(|p| Job {
                path: p.as_bytes().as_bstr(),
                mode: Mode::FILE,
                id: gix::ObjectId::null(gix::hash::Kind::Sha1),
                clone_from: None,
            })
            .collect()
    }

    fn file_indexes<'a, 'j>(jobs: &'a [Job<'j>]) -> Vec<(usize, &'a Job<'j>)> {
        jobs.iter().enumerate().collect()
    }

    #[test]
    fn groups_stay_inside_one_directory() {
        let jobs = jobs(&["a/1", "a/2", "b/3", "c/d/4", "c/d/5", "c/e/6", "top"]);
        let groups = directory_groups(&file_indexes(&jobs));
        assert_eq!(
            groups.iter().map(std::ops::Range::len).sum::<usize>(),
            jobs.len(),
            "every file lands in exactly one group"
        );
        let parent = |i: usize| jobs[i].path.rfind_byte(b'/');
        for group in &groups {
            let first = parent(group.start);
            assert!(
                group.clone().all(|i| parent(i) == first),
                "group {group:?} spans more than one directory"
            );
        }
    }

    #[test]
    fn groups_split_a_flat_directory_into_balanced_pieces() {
        let flat: Vec<String> = (0..(FILES_PER_GROUP * 2 + 7))
            .map(|i| format!("d/{i}"))
            .collect();
        let refs: Vec<&str> = flat.iter().map(String::as_str).collect();
        let jobs = jobs(&refs);
        let groups = directory_groups(&file_indexes(&jobs));
        assert!(
            groups.len() >= 3,
            "a flat directory must spread over workers"
        );
        assert!(
            groups.iter().all(|g| g.len() <= FILES_PER_GROUP),
            "no group may exceed the ceiling"
        );
        assert_eq!(
            groups.iter().map(std::ops::Range::len).sum::<usize>(),
            jobs.len()
        );
    }

    #[test]
    fn an_empty_plan_has_no_groups() {
        let none: IndexedJobs<'_, '_> = Vec::new();
        let groups: Vec<std::ops::Range<usize>> = directory_groups(&none);
        assert!(groups.is_empty(), "no files, no groups");
    }

    #[test]
    fn validate_path_rejects_escapes() {
        for bad in [
            "..",
            "a/../b",
            ".",
            "a/./b",
            ".git",
            "a/.git/config",
            ".GIT",
            "a/.Git",
            "git~1",
            ".git ",
            ".git.",
            "a//b",
            "",
        ] {
            assert!(
                validate_path(bad.into()).is_err(),
                "{bad:?} must be rejected"
            );
        }
        for good in [
            "a",
            "src/lib.rs",
            ".gitignore",
            ".github/workflows/ci.yml",
            "a.git",
        ] {
            assert!(
                validate_path(good.into()).is_ok(),
                "{good:?} must be accepted"
            );
        }
    }

    #[test]
    fn config_values_are_quoted() {
        assert_eq!(config_quote(br#"/a "b"\c"#), br#""/a \"b\"\\c""#.to_vec());
        assert_eq!(config_quote(b"x\ny"), b"\"x\\ny\"".to_vec());
    }

    #[test]
    fn names() {
        let n: GraftName = "auth".parse().unwrap();
        assert_eq!(branch_name(&n), "graft/auth");
        assert_eq!(
            pin_ref(GraftId::from_bytes([0xab; 16])),
            format!("refs/graft/{}", "ab".repeat(16))
        );
    }

    fn numbered(lines: usize) -> String {
        let mut text = String::new();
        for n in 1..=lines {
            let _ = writeln!(text, "line {n}");
        }
        text
    }

    fn range(start: u32, end: u32) -> LineRange {
        LineRange { start, end }
    }

    #[test]
    fn changed_line_ranges_are_the_changed_lines_without_context() {
        let base = numbered(300);
        let mut lines: Vec<String> = base.lines().map(|l| format!("{l}\n")).collect();
        lines[13] = "changed 14\n".to_owned();
        lines[200] = "changed 201\n".to_owned();
        lines[246] = "changed 247\n".to_owned();
        lines[247] = "changed 248\n".to_owned();
        let new: String = lines.concat();
        assert_eq!(
            changed_line_ranges(Some(base.as_bytes()), Some(new.as_bytes())),
            Some(vec![range(14, 14), range(201, 201), range(247, 248)])
        );
        assert_eq!(
            changed_line_ranges(Some(base.as_bytes()), Some(base.as_bytes())),
            Some(vec![]),
            "an unchanged file has no hunks"
        );
    }

    #[test]
    fn changed_line_ranges_name_the_gap_an_insertion_goes_into() {
        let base = b"a\nb\nc\n";
        assert_eq!(
            changed_line_ranges(Some(base), Some(b"a\nX\nb\nc\n")),
            Some(vec![range(2, 1)]),
            "an insertion before line 2 replaces no base line"
        );
        assert_eq!(
            changed_line_ranges(Some(base), Some(b"a\nb\nc\nX\n")),
            Some(vec![range(4, 3)]),
            "appending inserts before the line after the last"
        );
        assert_eq!(
            changed_line_ranges(None, Some(b"one\ntwo\n")),
            Some(vec![range(1, 0)]),
            "an added file has no base lines"
        );
        assert_eq!(
            changed_line_ranges(Some(base), None),
            Some(vec![range(1, 3)]),
            "a deleted file rewrites all of it"
        );
        assert_eq!(
            changed_line_ranges(Some(b"a\0b"), Some(b"a\0c")),
            None,
            "lines mean nothing in a binary file"
        );
    }

    #[test]
    fn ranges_overlap_only_where_they_share_base_lines() {
        assert!(!range(14, 16).overlaps(range(247, 250)));
        assert!(range(14, 16).overlaps(range(16, 20)));
        assert!(!range(14, 16).overlaps(range(17, 20)));
        assert!(range(2, 2).overlaps(range(2, 2)), "the same line rewritten");
        // An insertion before line 15 lands inside a rewritten 14..16.
        assert!(range(15, 14).overlaps(range(14, 16)));
        assert!(
            !range(14, 13).overlaps(range(14, 16)),
            "adjacent, not shared"
        );
        assert!(!range(17, 16).overlaps(range(14, 16)));
        assert!(
            range(15, 14).overlaps(range(15, 14)),
            "one gap, two writers"
        );
        assert!(!range(15, 14).overlaps(range(16, 15)), "two gaps apart");
    }

    #[test]
    fn unified_diff_of_names_dev_null_only_for_a_missing_side() {
        let path = Path::new("f.txt");
        let added = unified_diff_of(path, None, Some(b"one\n"));
        assert!(added.contains("--- /dev/null"), "{added}");
        assert!(added.contains("+++ b/f.txt"), "{added}");
        let filled = unified_diff_of(path, Some(b""), Some(b"one\n"));
        assert!(
            filled.contains("--- a/f.txt"),
            "an empty file still exists: {filled}"
        );
        let deleted = unified_diff_of(path, Some(b"one\n"), None);
        assert!(deleted.contains("+++ /dev/null"), "{deleted}");
    }
}
