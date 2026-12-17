//! Root access for Graft.
//!
//! A Root is the main repository: its git object store plus the layer cache
//! of shared, content-addressed directory trees (for example `node_modules`).
//! This crate opens repositories with `gix`, derives each Root's [`RootId`],
//! and resolves refs and commits. [`graft`] builds and inspects the small
//! git repositories that back reflink grafts, sharing Root's object store.
//! Objects are read lazily; nothing here shells out to `git`.
//!
//! [`tree`] reads trees and blobs one at a time for virtual grafts.
//!
//! [`worktree`] registers grafts as git linked worktrees of Root, so every
//! tool that lists worktrees lists them (opt-in, ADR 0036).
//!
//! [`layer`] owns the layer cache: shared directory trees such as
//! `node_modules`, keyed by the hash of their declared inputs.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use graft_core::{CommitId, RootId};

pub mod graft;
pub mod layer;
pub mod tree;
pub mod worktree;

/// Errors from opening or reading a repository.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RootError {
    /// No git repository contains the path.
    #[error("not a git repository: {} (run graft inside a git working tree)", path.display())]
    NotARepository {
        /// The path that was searched from.
        path: PathBuf,
    },

    /// The repository has no working tree, so it cannot be a Root.
    #[error("{} is a bare repository; a Root needs a working tree", path.display())]
    Bare {
        /// The repository's git directory.
        path: PathBuf,
    },

    /// HEAD does not point at a commit yet.
    #[error("{} has no commits yet; make a first commit before registering it", path.display())]
    NoCommits {
        /// The working tree.
        path: PathBuf,
    },

    /// A revision did not resolve to a commit.
    #[error("cannot resolve {rev:?} to a commit: {reason}")]
    BadRevision {
        /// The revision as given.
        rev: String,
        /// Why it failed.
        reason: String,
    },

    /// A path could not be canonicalised.
    #[error("cannot resolve {}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },

    /// A path in a tree could escape the working tree or touch `.git`.
    #[error("refusing unsafe path {path:?} in the tree: {reason}")]
    UnsafePath {
        /// The path as stored in the tree.
        path: String,
        /// Why it is unsafe.
        reason: String,
    },

    /// Something Graft would create already exists and is not its own.
    #[error("{reason}")]
    AlreadyExists {
        /// What exists, and what to do about it.
        reason: String,
    },

    /// The repository uses a configuration Graft does not support yet.
    #[error("unsupported repository: {reason}")]
    Unsupported {
        /// What is unsupported.
        reason: String,
    },

    /// Reading from the object store or refs failed.
    #[error("{action}: {source}")]
    Git {
        /// What was being attempted.
        action: &'static str,
        /// The underlying `gix` error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

/// Result alias using [`RootError`].
pub type Result<T, E = RootError> = std::result::Result<T, E>;

pub(crate) fn git_err(
    action: &'static str,
) -> impl FnOnce(Box<dyn std::error::Error + Send + Sync>) -> RootError {
    move |source| RootError::Git { action, source }
}

/// Domain separator for [`derive_root_id`], so a Root ID can never collide
/// with another blake3 use. Bumping it changes every Root ID.
const ROOT_ID_CONTEXT: &str = "graft root-id v1";

/// Derives the [`RootId`] for a repository from the canonical path of its
/// working tree and its first commit (see [`Repo::first_commit`]).
///
/// The ID is the first 16 bytes of `blake3::derive_key` over
/// `<path bytes> NUL <commit hex>`. On Unix the path bytes are the raw
/// `OsStr` bytes, so non-UTF-8 paths are handled exactly.
#[must_use]
pub fn derive_root_id(canonical_path: &Path, first_commit: &CommitId) -> RootId {
    let mut hasher = blake3::Hasher::new_derive_key(ROOT_ID_CONTEXT);
    hasher.update(&graft_core::path_to_bytes(canonical_path));
    hasher.update(&[0]);
    hasher.update(first_commit.as_str().as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; RootId::LEN];
    bytes.copy_from_slice(&digest.as_bytes()[..RootId::LEN]);
    RootId::from_bytes(bytes)
}

/// An open git repository with a working tree.
pub struct Repo {
    repo: gix::Repository,
    workdir: PathBuf,
}

impl std::fmt::Debug for Repo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repo")
            .field("workdir", &self.workdir)
            .finish_non_exhaustive()
    }
}

pub(crate) fn to_commit_id(id: gix::ObjectId) -> Result<CommitId> {
    id.to_string()
        .parse()
        .map_err(|e: graft_core::ParseIdError| RootError::Git {
            action: "reading an object id",
            source: Box::new(e),
        })
}

/// What a reference must be for [`Repo::set_ref`] to move it.
#[derive(Debug, Clone, Copy)]
pub enum RefExpect<'a> {
    /// Whatever it is now.
    Any,
    /// It must not exist yet: this creates it.
    Missing,
    /// It must exist and point at this commit.
    At(&'a CommitId),
}

/// The branch a pull request would target (ADR 0073), as git names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultBranch {
    /// `origin/main` for a remote-tracking branch, or `main` for a local
    /// one.
    pub name: String,
    /// The commit the branch points at.
    pub commit: CommitId,
}

/// How one commit stands against another on the history graph.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Divergence {
    /// Commits in the first commit's ancestry that the second lacks.
    pub ahead: usize,
    /// Commits in the second commit's ancestry that the first lacks.
    pub behind: usize,
}

/// The gix object id of `id`.
fn object_id(id: &CommitId) -> Result<gix::ObjectId> {
    gix::ObjectId::from_hex(id.as_str().as_bytes())
        .map_err(|e| git_err("parsing a commit id")(Box::new(e)))
}

/// One change to put into a tree with [`Repo::tree_with_edits`].
#[derive(Debug, Clone)]
pub struct TreeEdit {
    /// The path from the top of the tree, `/`-separated.
    pub path: PathBuf,
    /// The file's contents as they are in the working tree (a symlink's
    /// target for [`TreeEdit::mode`] `0o120000`), or `None` to remove the
    /// path.
    pub content: Option<Vec<u8>>,
    /// The file's git mode: `0o100644`, `0o100755` or `0o120000`.
    pub mode: u32,
}

/// The path a tree entry's name makes, one component of it.
fn name_path(name: &[u8]) -> Result<PathBuf> {
    Ok(gix::path::from_bstr(gix::bstr::BStr::new(name))
        .map_err(|e| git_err("converting a path")(Box::new(e)))?
        .into_owned())
}

/// One version of a file, for deciding whether two of them are the same:
/// what the tree holds, or what an edit would write.
enum Now<'a> {
    /// A file already in a tree: its mode and blob.
    Oid(u32, gix::ObjectId),
    /// What an edit writes: its mode and the bytes it would store.
    Bytes(u32, &'a [u8]),
}

impl Now<'_> {
    fn mode(&self) -> u32 {
        match self {
            Self::Oid(mode, _) | Self::Bytes(mode, _) => *mode,
        }
    }
}

/// One entry of a tree, as [`Repo::differing_files`] compares them.
struct Held {
    /// It is a directory.
    tree: bool,
    /// Its git mode.
    mode: u32,
    /// The object it names.
    id: gix::ObjectId,
}

/// Whether `edit` is a regular file, whose content git's filters rewrite.
fn is_file(edit: &TreeEdit) -> bool {
    edit.content.is_some() && matches!(edit.mode, 0o100_644 | 0o100_755)
}

/// `data` as git stores it: through the clean filters `attributes` at
/// `rela_path` select.
fn clean(
    pipeline: &mut gix::filter::Pipeline<'_>,
    data: &[u8],
    rela_path: &Path,
    index: &gix::index::State,
) -> Result<Vec<u8>> {
    use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
    use std::io::Read as _;

    let mut src = std::io::Cursor::new(data);
    let outcome = pipeline
        .convert_to_git(&mut src, rela_path, index)
        .map_err(|e| git_err("applying git filters")(Box::new(e)))?;
    match outcome {
        ToGitOutcome::Unchanged(read) => {
            let mut out = Vec::with_capacity(data.len());
            read.read_to_end(&mut out)
                .map_err(|e| git_err("applying git filters")(Box::new(e)))?;
            Ok(out)
        }
        ToGitOutcome::Buffer(buf) => Ok(buf.to_vec()),
        ToGitOutcome::Process(mut read) => {
            let mut out = Vec::new();
            read.read_to_end(&mut out)
                .map_err(|e| git_err("applying git filters")(Box::new(e)))?;
            Ok(out)
        }
    }
}

impl Repo {
    /// Finds the repository containing `path`, searching upwards like `git`.
    ///
    /// # Errors
    ///
    /// [`RootError::NotARepository`] if no repository contains `path`,
    /// [`RootError::Bare`] if it has no working tree, [`RootError::Io`] if
    /// `path` cannot be canonicalised.
    pub fn discover(path: &Path) -> Result<Self> {
        let start = path.canonicalize().map_err(|source| RootError::Io {
            path: path.to_owned(),
            source,
        })?;
        // Distinguish "no repository here" from real failures before opening.
        if let Err(e) = gix::discover::upwards(&start) {
            use gix::discover::upwards::Error as E;
            let not_found = matches!(
                e.downcast_any_ref::<E>(),
                Some(
                    E::NoGitRepository { .. }
                        | E::NoGitRepositoryWithinCeiling { .. }
                        | E::NoGitRepositoryWithinFs { .. }
                )
            );
            return Err(if not_found {
                RootError::NotARepository { path: start }
            } else {
                git_err("searching for a repository")(Box::new(e))
            });
        }
        let repo =
            gix::discover(&start).map_err(|e| git_err("opening the repository")(Box::new(e)))?;
        let Some(workdir) = repo.workdir() else {
            return Err(RootError::Bare {
                path: repo.git_dir().to_owned(),
            });
        };
        let workdir = workdir.canonicalize().map_err(|source| RootError::Io {
            path: workdir.to_owned(),
            source,
        })?;
        Ok(Self { repo, workdir })
    }

    /// The canonical path of the working tree's top level.
    #[must_use]
    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// The repository's git directory (`.git`, or the worktree's git dir).
    #[must_use]
    pub fn git_dir(&self) -> &Path {
        self.repo.git_dir()
    }

    /// The commit HEAD points at.
    ///
    /// # Errors
    ///
    /// [`RootError::NoCommits`] if HEAD is unborn.
    pub fn head_commit(&self) -> Result<CommitId> {
        let mut head = self
            .repo
            .head()
            .map_err(|e| git_err("reading HEAD")(Box::new(e)))?;
        if head.is_unborn() {
            return Err(RootError::NoCommits {
                path: self.workdir.clone(),
            });
        }
        let commit = head
            .peel_to_commit()
            .map_err(|e| git_err("peeling HEAD to a commit")(Box::new(e)))?;
        to_commit_id(commit.id)
    }

    /// The full name of the branch HEAD points at (e.g. `refs/heads/main`),
    /// or `None` when HEAD is detached.
    ///
    /// # Errors
    ///
    /// If HEAD cannot be read.
    pub fn head_ref(&self) -> Result<Option<String>> {
        let name = self
            .repo
            .head_name()
            .map_err(|e| git_err("reading HEAD")(Box::new(e)))?;
        Ok(name.map(|n| n.as_bstr().to_string()))
    }

    /// Whether `rev` names a branch: a local branch (`main`, `feature/x`)
    /// or a remote-tracking one (`origin/main`), rather than a tag or a
    /// commit. A name already written in full (`refs/heads/x`) is checked
    /// as given.
    #[must_use]
    pub fn names_branch(&self, rev: &str) -> bool {
        let candidates: Vec<String> = if rev.starts_with("refs/") {
            vec![rev.to_owned()]
        } else {
            vec![format!("refs/heads/{rev}"), format!("refs/remotes/{rev}")]
        };
        candidates
            .iter()
            .any(|name| self.repo.find_reference(name.as_str()).is_ok())
    }

    /// Resolves a revision (`main`, `HEAD~2`, a commit hash, a tag) to the
    /// commit it names, peeling annotated tags.
    ///
    /// # Errors
    ///
    /// [`RootError::BadRevision`] if it does not name a commit.
    pub fn resolve_commit(&self, rev: &str) -> Result<CommitId> {
        let bad = |reason: String| RootError::BadRevision {
            rev: rev.to_owned(),
            reason,
        };
        let id = self
            .repo
            .rev_parse_single(rev)
            .map_err(|e| bad(e.to_string()))?;
        let commit = id
            .object()
            .map_err(|e| bad(e.to_string()))?
            .peel_to_commit()
            .map_err(|e| bad(e.to_string()))?;
        to_commit_id(commit.id)
    }

    /// Whether the object store contains the commit `id`.
    #[must_use]
    pub fn has_commit(&self, id: &CommitId) -> bool {
        let Ok(oid) = gix::ObjectId::from_hex(id.as_str().as_bytes()) else {
            return false;
        };
        self.repo.find_commit(oid).is_ok()
    }

    /// The branch a pull request would target: the repository's default
    /// branch, and the commit it points at.
    ///
    /// In order: the remote-tracking branch `refs/remotes/<remote>/HEAD`
    /// names (`origin` first, since that is where `git clone` puts the
    /// branch a pull request targets), then `<remote>/main` and
    /// `<remote>/master` in that order, then a local `main` or `master`.
    /// `None` when the repository has none of them, so nothing says which
    /// branch is the default.
    ///
    /// # Errors
    ///
    /// Git errors reading the configuration or the references.
    pub fn default_branch(&self) -> Result<Option<DefaultBranch>> {
        let mut remotes: Vec<String> = self
            .repo
            .remote_names()
            .into_iter()
            .map(|name| name.to_string())
            .collect();
        // `origin` first, the rest in the bytewise order gix gives them.
        remotes.sort_by_key(|remote| (remote != "origin", remote.clone()));
        for remote in &remotes {
            if let Some(branch) = self.remote_head(remote)? {
                return Ok(Some(branch));
            }
        }
        for remote in &remotes {
            for name in ["main", "master"] {
                let reference = format!("refs/remotes/{remote}/{name}");
                if let Some(commit) = self.commit_of(&reference)? {
                    return Ok(Some(DefaultBranch {
                        name: format!("{remote}/{name}"),
                        commit,
                    }));
                }
            }
        }
        for name in ["main", "master"] {
            if let Some(commit) = self.commit_of(&format!("refs/heads/{name}"))? {
                return Ok(Some(DefaultBranch {
                    name: name.to_owned(),
                    commit,
                }));
            }
        }
        Ok(None)
    }

    /// What `refs/remotes/<remote>/HEAD` names, when git has set it.
    fn remote_head(&self, remote: &str) -> Result<Option<DefaultBranch>> {
        let head = format!("refs/remotes/{remote}/HEAD");
        let Some(reference) = self
            .repo
            .try_find_reference(head.as_str())
            .map_err(|e| git_err("reading a remote's HEAD")(Box::new(e)))?
        else {
            return Ok(None);
        };
        let gix::refs::TargetRef::Symbolic(target) = reference.target() else {
            // A remote HEAD stored as a plain commit names no branch.
            return Ok(None);
        };
        let target = target.as_bstr().to_string();
        let Some(commit) = self.commit_of(&target)? else {
            return Ok(None);
        };
        let prefix = format!("refs/remotes/{remote}/");
        let Some(name) = target.strip_prefix(&prefix) else {
            return Ok(None);
        };
        Ok(Some(DefaultBranch {
            name: format!("{remote}/{name}"),
            commit,
        }))
    }

    /// The commit the reference `name` points at, peeling tags; `None` when
    /// there is no such reference or it names no commit.
    fn commit_of(&self, name: &str) -> Result<Option<CommitId>> {
        let Some(mut reference) = self
            .repo
            .try_find_reference(name)
            .map_err(|e| git_err("reading a reference")(Box::new(e)))?
        else {
            return Ok(None);
        };
        let Ok(commit) = reference.peel_to_commit() else {
            return Ok(None);
        };
        to_commit_id(commit.id).map(Some)
    }

    /// How `tip` stands against `other` on the history graph.
    ///
    /// # Errors
    ///
    /// [`RootError::Git`] if either commit is not in the object store, or a
    /// history walk fails.
    pub fn divergence(&self, tip: &CommitId, other: &CommitId) -> Result<Divergence> {
        if !self.has_commit(tip) || !self.has_commit(other) {
            return Err(git_err("comparing history")(Box::from(
                "a commit to compare is not in the object store",
            )));
        }
        Ok(Divergence {
            ahead: self.commits_not_in(tip, other)?,
            behind: self.commits_not_in(other, tip)?,
        })
    }

    /// Counts the commits in `tip`'s ancestry that are not in `other`'s.
    fn commits_not_in(&self, tip: &CommitId, other: &CommitId) -> Result<usize> {
        let walk = self
            .repo
            .rev_walk([object_id(tip)?])
            .with_hidden([object_id(other)?])
            .all()
            .map_err(|e| git_err("walking history")(Box::new(e)))?;
        let mut count = 0;
        for item in walk {
            item.map_err(|e| git_err("walking history")(Box::new(e)))?;
            count += 1;
        }
        Ok(count)
    }

    /// The first commit of the history HEAD is on: follow first parents
    /// from HEAD until a commit has none. In a shallow clone, the walk stops
    /// at the shallow boundary.
    ///
    /// This walks the whole first-parent chain, so it is only done when a
    /// Root is registered; afterwards the result is read from the store.
    ///
    /// # Errors
    ///
    /// [`RootError::NoCommits`] if HEAD is unborn, or if a commit cannot be
    /// read.
    pub fn first_commit(&self) -> Result<CommitId> {
        let head = self.head_commit()?;
        let mut id = gix::ObjectId::from_hex(head.as_str().as_bytes())
            .map_err(|e| git_err("parsing HEAD")(Box::new(e)))?;
        loop {
            let commit = self
                .repo
                .find_commit(id)
                .map_err(|e| git_err("reading a commit")(Box::new(e)))?;
            match commit.parent_ids().next() {
                Some(parent) if self.repo.has_object(parent) => id = parent.detach(),
                _ => return to_commit_id(id),
            }
        }
    }

    /// The contents of the file at `path` in `commit`'s tree, or `None` if
    /// there is no such file. Symlinks yield their target.
    ///
    /// # Errors
    ///
    /// If the commit or tree cannot be read, or `path` names a directory.
    pub fn read_file_at(&self, commit: &CommitId, path: &Path) -> Result<Option<Vec<u8>>> {
        let tree = self.tree_at(commit)?;
        let entry = tree
            .lookup_entry_by_path(path)
            .map_err(|e| git_err("reading a tree")(Box::new(e)))?;
        let Some(entry) = entry else {
            return Ok(None);
        };
        if !entry.mode().is_blob_or_symlink() {
            return Err(RootError::BadRevision {
                rev: format!("{}:{}", commit.short(7), path.display()),
                reason: "is not a file".to_owned(),
            });
        }
        let blob = self
            .repo
            .find_blob(entry.object_id())
            .map_err(|e| git_err("reading a blob")(Box::new(e)))?;
        Ok(Some(blob.data.clone()))
    }

    /// The id of `commit`'s tree.
    ///
    /// # Errors
    ///
    /// If the commit or tree cannot be read.
    pub fn tree_of(&self, commit: &CommitId) -> Result<String> {
        Ok(self.tree_at(commit)?.id().to_string())
    }

    /// `commit`'s tree with `edits` applied, written to the object store.
    ///
    /// This is the tree `git add` then `git commit` would record in a
    /// checkout of `commit` with those files written into it, without the
    /// checkout: content goes through the clean filters git applies
    /// (`text`, `eol`, `ident`, external `filter` drivers), and only the
    /// trees along the edited paths are read, rewritten and written.
    ///
    /// # Errors
    ///
    /// If a path is unsafe, a mode is not one a tree holds, or an object
    /// cannot be read or written.
    pub fn tree_with_edits(&self, commit: &CommitId, edits: &[TreeEdit]) -> Result<String> {
        let oid = gix::ObjectId::from_hex(commit.as_str().as_bytes())
            .map_err(|e| git_err("parsing a commit id")(Box::new(e)))?;
        let tree = self
            .repo
            .find_commit(oid)
            .map_err(|e| git_err("reading a commit")(Box::new(e)))?
            .tree()
            .map_err(|e| git_err("reading a tree")(Box::new(e)))?;
        let mut editor = tree
            .edit()
            .map_err(|e| git_err("editing a tree")(Box::new(e)))?;

        let mut written: Vec<Option<gix::ObjectId>> = vec![None; edits.len()];
        for (slot, data) in written.iter_mut().zip(self.cleaned_files(edits)?) {
            if let Some(data) = data {
                *slot = Some(
                    self.repo
                        .write_blob(data.as_slice())
                        .map_err(|e| git_err("writing a blob")(Box::new(e)))?
                        .detach(),
                );
            }
        }

        for (edit, blob) in edits.iter().zip(written) {
            let rela = gix::path::into_bstr(&edit.path)
                .map_err(|e| git_err("converting a path")(Box::new(e)))?;
            let Some(content) = &edit.content else {
                editor
                    .remove(rela.as_ref())
                    .map_err(|e| git_err("editing a tree")(Box::new(e)))?;
                continue;
            };
            let (kind, blob) = match (edit.mode, blob) {
                (0o100_644, Some(blob)) => (gix::object::tree::EntryKind::Blob, blob),
                (0o100_755, Some(blob)) => (gix::object::tree::EntryKind::BlobExecutable, blob),
                (0o120_000, None) => (
                    gix::object::tree::EntryKind::Link,
                    self.repo
                        .write_blob(content.as_slice())
                        .map_err(|e| git_err("writing a blob")(Box::new(e)))?
                        .detach(),
                ),
                (mode, _) => {
                    return Err(RootError::Unsupported {
                        reason: format!("{mode:o} is not a file mode a tree holds"),
                    });
                }
            };
            editor
                .upsert(rela.as_ref(), kind, blob)
                .map_err(|e| git_err("editing a tree")(Box::new(e)))?;
        }
        let id = editor
            .write()
            .map_err(|e| git_err("writing a tree")(Box::new(e)))?;
        Ok(id.detach().to_string())
    }

    /// What applying `edits` to `commit`'s tree changes in `parent`'s tree,
    /// as `git diff --name-status --no-renames` names it between `parent`
    /// and the tree the edits make: the paths a landing of those edits on
    /// `parent` writes, and how each one changes.
    ///
    /// Read-only, unlike [`Self::tree_with_edits`]: nothing is written to
    /// the object store, so a dry run can name the set it would land. A
    /// file a clean filter turns back into the bytes `parent` already has
    /// is not a change; one that differs only in the executable bit is.
    ///
    /// # Errors
    ///
    /// If a commit, tree or blob cannot be read.
    pub fn changes_with_edits(
        &self,
        commit: &CommitId,
        parent: &CommitId,
        edits: &[TreeEdit],
    ) -> Result<Vec<graft::Change>> {
        let base = self.tree_at(commit)?;
        let against = self.tree_at(parent)?;
        let mut candidates: BTreeSet<PathBuf> = edits.iter().map(|e| e.path.clone()).collect();
        // A path an edit removes or turns into a file takes everything
        // below it with it.
        for edit in edits {
            let held = Self::file_at(&base, &edit.path)?;
            if held.is_none()
                && let Some(entry) = base
                    .lookup_entry_by_path(&edit.path)
                    .map_err(|e| git_err("reading a tree")(Box::new(e)))?
                && entry.mode().is_tree()
            {
                self.add_files(
                    &Held {
                        tree: true,
                        mode: u32::from(entry.mode().value()),
                        id: entry.object_id(),
                    },
                    &edit.path,
                    &mut candidates,
                )?;
            }
        }
        if base.id() != against.id() {
            // Paths where `parent` has moved away from the base: the landing
            // writes the base's version back over them unless an edit says
            // otherwise.
            self.differing_files(&against, &base, Path::new(""), &mut candidates)?;
        }
        let cleaned = self.cleaned_files(edits)?;
        let mut changes = Vec::with_capacity(candidates.len());
        for path in candidates {
            let now = match edits
                .iter()
                .zip(&cleaned)
                .find(|(edit, _)| edit.path == path)
            {
                Some((edit, _)) if edit.content.is_none() => None,
                Some((edit, Some(data))) => Some(Now::Bytes(edit.mode, data)),
                Some((edit, None)) => Some(Now::Bytes(
                    edit.mode,
                    edit.content.as_deref().unwrap_or_default(),
                )),
                // An edit above this path replaced whatever was there.
                None if edits.iter().any(|e| path.starts_with(&e.path)) => None,
                None => Self::file_at(&base, &path)?.map(|(mode, id)| Now::Oid(mode, id)),
            };
            let before = Self::file_at(&against, &path)?.map(|(mode, id)| Now::Oid(mode, id));
            let kind = match (now, before) {
                (None, None) => continue,
                (None, Some(_)) => graft::ChangeKind::Deleted,
                (Some(_), None) => graft::ChangeKind::Added,
                (Some(now), Some(before)) => {
                    if self.same_file(&now, &before)? {
                        continue;
                    }
                    graft::ChangeKind::Modified
                }
            };
            changes.push(graft::Change { path, kind });
        }
        Ok(changes)
    }

    /// `edits`' regular files as git would store them (clean filters
    /// applied); `None` for every other edit, whose content is written as
    /// it is.
    fn cleaned_files(&self, edits: &[TreeEdit]) -> Result<Vec<Option<Vec<u8>>>> {
        let mut cleaned = vec![None; edits.len()];
        if !edits.iter().any(is_file) {
            return Ok(cleaned);
        }
        // The pipeline that reads the attributes is loaded once for all of
        // them.
        let (mut pipeline, index) = self
            .repo
            .filter_pipeline(None)
            .map_err(|e| git_err("loading git filters")(Box::new(e)))?;
        let state: &gix::index::State = match &index {
            gix::worktree::IndexPersistedOrInMemory::Persisted(f) => f,
            gix::worktree::IndexPersistedOrInMemory::InMemory(f) => f,
        };
        for (slot, edit) in cleaned.iter_mut().zip(edits) {
            if !is_file(edit) {
                continue;
            }
            *slot = Some(clean(
                &mut pipeline,
                edit.content.as_deref().unwrap_or_default(),
                edit.path.as_path(),
                state,
            )?);
        }
        Ok(cleaned)
    }

    /// The file at `path` in `tree`: its git mode and object id. `None` if
    /// the tree has nothing there, or a directory.
    fn file_at(tree: &gix::Tree<'_>, path: &Path) -> Result<Option<(u32, gix::ObjectId)>> {
        let entry = tree
            .lookup_entry_by_path(path)
            .map_err(|e| git_err("reading a tree")(Box::new(e)))?;
        let Some(entry) = entry else {
            return Ok(None);
        };
        let mode = entry.mode();
        if mode.is_tree() {
            return Ok(None);
        }
        Ok(Some((u32::from(mode.value()), entry.object_id())))
    }

    /// Whether two versions of one path are the same file: the same mode
    /// and the same bytes.
    fn same_file(&self, a: &Now<'_>, b: &Now<'_>) -> Result<bool> {
        if a.mode() != b.mode() {
            return Ok(false);
        }
        Ok(match (a, b) {
            (Now::Oid(a, _), Now::Oid(b, _)) => a == b,
            (Now::Bytes(_, bytes), Now::Oid(_, id)) => *bytes == self.blob(id)?,
            (Now::Oid(_, id), Now::Bytes(_, bytes)) => self.blob(id)? == *bytes,
            (Now::Bytes(_, a), Now::Bytes(_, b)) => a == b,
        })
    }

    /// The bytes of a blob.
    fn blob(&self, id: &gix::ObjectId) -> Result<Vec<u8>> {
        Ok(self
            .repo
            .find_blob(*id)
            .map_err(|e| git_err("reading a blob")(Box::new(e)))?
            .data
            .clone())
    }

    /// Adds every file path where `a` and `b` differ, both read from `at`
    /// (empty at the top), expanding a directory only one of them has into
    /// its files: what `git diff --name-only --no-renames` names between
    /// the two trees.
    fn differing_files(
        &self,
        a: &gix::Tree<'_>,
        b: &gix::Tree<'_>,
        at: &Path,
        out: &mut BTreeSet<PathBuf>,
    ) -> Result<()> {
        if a.id() == b.id() {
            return Ok(());
        }
        let mut right = Self::entries(b)?;
        for (name, entry) in Self::entries(a)? {
            let path = at.join(name_path(&name)?);
            match right.remove(&name) {
                None => self.add_files(&entry, &path, out)?,
                Some(theirs) => match (entry.tree, theirs.tree) {
                    (true, true) => {
                        let (left, right) =
                            (self.find_tree(&entry.id)?, self.find_tree(&theirs.id)?);
                        self.differing_files(&left, &right, &path, out)?;
                    }
                    // A file where the other side has a directory: git
                    // names the directory's files and the file.
                    (true, false) => {
                        self.add_files(&entry, &path, out)?;
                        out.insert(path);
                    }
                    (false, true) => {
                        self.add_files(&theirs, &path, out)?;
                        out.insert(path);
                    }
                    (false, false) => {
                        if entry.id != theirs.id || entry.mode != theirs.mode {
                            out.insert(path);
                        }
                    }
                },
            }
        }
        for (name, entry) in right {
            let path = at.join(name_path(&name)?);
            self.add_files(&entry, &path, out)?;
        }
        Ok(())
    }

    /// `tree`'s entries by name.
    fn entries(tree: &gix::Tree<'_>) -> Result<BTreeMap<Vec<u8>, Held>> {
        tree.iter()
            .map(|entry| {
                let entry = entry.map_err(|e| git_err("reading a tree")(Box::new(e)))?;
                Ok((
                    entry.filename().to_vec(),
                    Held {
                        tree: entry.mode().is_tree(),
                        mode: u32::from(entry.mode().value()),
                        id: entry.object_id(),
                    },
                ))
            })
            .collect()
    }

    /// Adds `path` if it is a file, or every file below it if it is a
    /// directory.
    fn add_files(&self, held: &Held, path: &Path, out: &mut BTreeSet<PathBuf>) -> Result<()> {
        if !held.tree {
            out.insert(path.to_owned());
            return Ok(());
        }
        for (name, entry) in Self::entries(&self.find_tree(&held.id)?)? {
            let below = path.join(name_path(&name)?);
            self.add_files(&entry, &below, out)?;
        }
        Ok(())
    }

    fn find_tree(&self, id: &gix::ObjectId) -> Result<gix::Tree<'_>> {
        self.repo
            .find_tree(*id)
            .map_err(|e| git_err("reading a tree")(Box::new(e)))
    }

    /// Points `refname` at `commit`, provided the reference is still what
    /// `expect` says.
    ///
    /// The update is git's own: a lock file, the compare, then the move, so
    /// a concurrent update is never overwritten and a failure leaves the
    /// reference as it was.
    ///
    /// # Errors
    ///
    /// If the name is not a valid reference, the reference is not what
    /// `expect` says, or the move fails.
    pub fn set_ref(
        &self,
        refname: &str,
        commit: &CommitId,
        expect: RefExpect<'_>,
        log_message: &str,
    ) -> Result<()> {
        use gix::refs::transaction::PreviousValue;

        let expected = match expect {
            RefExpect::Any => PreviousValue::Any,
            RefExpect::Missing => PreviousValue::MustNotExist,
            RefExpect::At(previous) => {
                PreviousValue::MustExistAndMatch(gix::refs::Target::Object(object_id(previous)?))
            }
        };
        let fallback;
        // A reflog entry needs a committer. Like git, which falls back to a
        // default identity for reflogs, use one when the user has none
        // configured (as on a fresh CI runner).
        let repo = if self.repo.committer().is_some() {
            &self.repo
        } else {
            let mut r = self.repo.clone();
            {
                let mut config = r.config_snapshot_mut();
                for (key, value) in [
                    ("committer.name", "Graft"),
                    ("committer.email", "graft@localhost"),
                ] {
                    config
                        .set_raw_value(key, value)
                        .map_err(|e| git_err("setting a fallback committer")(Box::new(e)))?;
                }
            }
            fallback = r;
            &fallback
        };
        repo.reference(refname, object_id(commit)?, expected, log_message)
            .map_err(|e| git_err("updating a reference")(Box::new(e)))?;
        Ok(())
    }

    /// A boolean from the repository's configuration, as `git config
    /// --bool` reads it; `None` when it is not set.
    #[must_use]
    pub fn config_bool(&self, key: &str) -> Option<bool> {
        self.repo.config_snapshot().boolean(key)
    }

    /// Whether `commit`'s tree has anything (file or directory) at `path`.
    ///
    /// # Errors
    ///
    /// If the commit or tree cannot be read.
    pub fn tree_has(&self, commit: &CommitId, path: &Path) -> Result<bool> {
        Ok(self
            .tree_at(commit)?
            .lookup_entry_by_path(path)
            .map_err(|e| git_err("reading a tree")(Box::new(e)))?
            .is_some())
    }

    fn tree_at(&self, commit: &CommitId) -> Result<gix::Tree<'_>> {
        let oid = gix::ObjectId::from_hex(commit.as_str().as_bytes())
            .map_err(|e| git_err("parsing a commit id")(Box::new(e)))?;
        self.repo
            .find_commit(oid)
            .map_err(|e| git_err("reading a commit")(Box::new(e)))?
            .tree()
            .map_err(|e| git_err("reading a tree")(Box::new(e)))
    }

    /// Every path this repository's working tree would report as changed
    /// against HEAD — staged, unstaged or (with `untracked`) untracked — the
    /// way `git status --porcelain --untracked-files=<all|no>` answers it.
    ///
    /// Answered in process from the index and stat data, so a caller that only
    /// needs to know whether the tree is clean does not pay for a `git status`
    /// process and its walk.
    ///
    /// # Errors
    ///
    /// Git and I/O errors.
    pub fn dirty_paths(&self, untracked: bool) -> Result<Vec<PathBuf>> {
        let platform = self
            .repo
            .status(gix::progress::Discard)
            .map_err(|e| git_err("starting a status")(Box::new(e)))?
            .untracked_files(if untracked {
                gix::status::UntrackedFiles::Files
            } else {
                gix::status::UntrackedFiles::None
            })
            .index_worktree_submodules(None)
            .index_worktree_rewrites(None)
            .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled);
        let iter = platform
            .into_iter(Vec::new())
            .map_err(|e| git_err("running a status")(Box::new(e)))?;
        let mut paths = Vec::new();
        for item in iter {
            let item = item.map_err(|e| git_err("running a status")(Box::new(e)))?;
            let path = gix::path::from_bstr(item.location())
                .map_err(|e| git_err("converting a status path")(Box::new(e)))?
                .into_owned();
            paths.push(path);
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Whether git would convert line endings on the way in or out because
    /// `core.autocrlf` is `true` or `input`: the one reason a path with no
    /// attribute of its own still has two forms.
    #[must_use]
    pub fn converts_line_endings(&self) -> bool {
        self.repo
            .config_snapshot()
            .string("core.autocrlf")
            .is_some_and(|v| {
                let v = String::from_utf8_lossy(&v).to_ascii_lowercase();
                v == "true" || v == "input"
            })
    }

    /// The first line of `commit`'s message, without a trailing newline;
    /// `None` if it has no message.
    ///
    /// # Errors
    ///
    /// If the commit cannot be read.
    pub fn subject(&self, commit: &CommitId) -> Result<Option<String>> {
        let oid = gix::ObjectId::from_hex(commit.as_str().as_bytes())
            .map_err(|e| git_err("parsing a commit id")(Box::new(e)))?;
        let commit = self
            .repo
            .find_commit(oid)
            .map_err(|e| git_err("reading a commit")(Box::new(e)))?;
        Ok(commit.message_raw().ok().map(|m| {
            let m = String::from_utf8_lossy(m);
            m.lines().next().unwrap_or_default().trim_end().to_owned()
        }))
    }

    /// Copies into this repository every object `new` needs that it does not
    /// have yet, reading them through the object store of the repository at
    /// `from` (a graft checkout, which shares this one's objects through
    /// `objects/info/alternates`).
    ///
    /// This is what makes a landing cheap: a commit built in a scratch
    /// checkout adds a handful of objects, and copying them is a few file
    /// writes instead of a `git push` that spawns `receive-pack`,
    /// `pack-objects` and `unpack-objects`. Returns how many were copied.
    ///
    /// # Errors
    ///
    /// If an object cannot be read from `from` or written here.
    pub fn copy_objects_from(&self, from: &Path, new: &CommitId) -> Result<usize> {
        use gix::objs::Write as _;
        let source =
            gix::open(from).map_err(|e| git_err("opening a graft checkout")(Box::new(e)))?;
        let target = new
            .as_str()
            .parse::<gix::ObjectId>()
            .map_err(|e| git_err("parsing a commit id")(Box::new(e)))?;
        let mut stack = vec![target];
        let mut copied = 0;
        let mut seen = std::collections::HashSet::new();
        while let Some(oid) = stack.pop() {
            if !seen.insert(oid) || self.repo.has_object(oid) {
                continue;
            }
            let object = source
                .find_object(oid)
                .map_err(|e| git_err("reading an object")(Box::new(e)))?;
            let kind = object.kind;
            let data = object.data.clone();
            match kind {
                gix::object::Kind::Commit => {
                    let commit = object
                        .try_into_commit()
                        .map_err(|e| git_err("reading a commit")(Box::new(e)))?;
                    for parent in commit.parent_ids() {
                        stack.push(parent.detach());
                    }
                    stack.push(
                        commit
                            .tree_id()
                            .map_err(|e| git_err("reading a tree")(Box::new(e)))?
                            .detach(),
                    );
                }
                gix::object::Kind::Tree => {
                    let tree = object
                        .try_into_tree()
                        .map_err(|e| git_err("reading a tree")(Box::new(e)))?;
                    for entry in tree.iter() {
                        let entry =
                            entry.map_err(|e| git_err("reading a tree entry")(Box::new(e)))?;
                        if entry.mode().is_tree() || entry.mode().is_blob_or_symlink() {
                            stack.push(entry.object_id());
                        }
                    }
                }
                gix::object::Kind::Blob | gix::object::Kind::Tag => {}
            }
            self.repo
                .write_buf(kind, &data)
                .map_err(|e| git_err("writing an object")(Box::new(e)))?;
            copied += 1;
        }
        Ok(copied)
    }

    /// The [`RootId`] this repository would be registered under now.
    ///
    /// # Errors
    ///
    /// As for [`Repo::first_commit`].
    pub fn derive_root_id(&self) -> Result<(RootId, CommitId)> {
        let first = self.first_commit()?;
        Ok((derive_root_id(&self.workdir, &first), first))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_id_depends_on_path_and_commit() {
        let a: CommitId = "a".repeat(40).parse().unwrap();
        let b: CommitId = "b".repeat(40).parse().unwrap();
        let p = Path::new("/src/app");
        let q = Path::new("/src/app2");
        assert_eq!(derive_root_id(p, &a), derive_root_id(p, &a));
        assert_ne!(derive_root_id(p, &a), derive_root_id(p, &b));
        assert_ne!(derive_root_id(p, &a), derive_root_id(q, &a));
    }

    #[test]
    fn root_id_is_stable_across_releases() {
        // Changing this breaks every registered Root; bump the on-disk format.
        let commit: CommitId = "0123456789abcdef0123456789abcdef01234567".parse().unwrap();
        let id = derive_root_id(Path::new("/home/dev/project"), &commit);
        assert_eq!(id.to_string(), EXPECTED_ROOT_ID);
    }

    const EXPECTED_ROOT_ID: &str = "3c3c5222e9d0085488443cc4221de3fa";
}
