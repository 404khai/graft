//! Finding and registering the Root for a repository.
//!
//! A Root's directory is named by its [`RootId`], which is derived from the
//! repository's canonical path and its first commit (ADR 0002). Deriving it
//! needs a walk of the first-parent history, so it is done once, at
//! registration. Every later lookup scans `$GRAFT_HOME/roots/` for a
//! database whose recorded path is this repository and whose first commit
//! the repository still contains.

use std::path::{Path, PathBuf};

use graft_core::{GraftHome, GraftName, RootId, Timestamp};
use graft_root::Repo;

use crate::{
    GraftRecord, Registration, Result, RootRecord, SCHEMA_VERSION, Standing, Store, StoreError,
};

/// Every registered Root under `home`, sorted by path then ID.
///
/// Directories that are not Root directories, or whose database is still
/// being created by another process, are skipped. A database that cannot be
/// read is logged and skipped, so one damaged Root never hides the others.
///
/// # Errors
///
/// Only if `$GRAFT_HOME/roots` exists but cannot be listed.
pub fn list_roots(home: &GraftHome) -> Result<Vec<(RootRecord, Store)>> {
    let dir = home.roots_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(StoreError::Io {
                action: "listing",
                path: dir,
                source,
            });
        }
    };
    let mut roots = Vec::new();
    for entry in entries.flatten() {
        let Some(id) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<RootId>().ok())
        else {
            continue;
        };
        let root_dir = entry.path();
        if !Store::db_path(&root_dir).is_file() {
            continue;
        }
        match Store::open(&root_dir).and_then(|store| Ok((store.root()?, store))) {
            Ok((record, store)) if record.id == id => roots.push((record, store)),
            Ok((record, _)) => {
                tracing::warn!(dir = %root_dir.display(), found = %record.id, "Root directory name does not match its database; skipping");
            }
            Err(StoreError::NotInitialised { .. }) => {}
            Err(e) => {
                tracing::warn!(dir = %root_dir.display(), error = %e, "cannot read Root database; skipping");
            }
        }
    }
    roots.sort_by(|(a, _), (b, _)| (&a.path, a.id).cmp(&(&b.path, b.id)));
    Ok(roots)
}

/// The registered Root for `repo`, if there is one.
///
/// If the path has been registered more than once (the repository was
/// replaced by an unrelated one at the same path, then registered again),
/// the Root whose first commit `repo` contains wins; ties go to the most
/// recently registered.
///
/// # Errors
///
/// As for [`list_roots`].
pub fn find_root(home: &GraftHome, repo: &Repo) -> Result<Option<(RootRecord, Store)>> {
    Ok(find_by_path(home, repo.workdir())?
        .into_iter()
        .filter(|(record, _)| repo.has_commit(&record.first_commit))
        .max_by_key(|(record, _)| record.registered_at))
}

fn find_by_path(home: &GraftHome, path: &Path) -> Result<Vec<(RootRecord, Store)>> {
    Ok(list_roots(home)?
        .into_iter()
        .filter(|(record, _)| record.path == path)
        .collect())
}

/// Registers `repo` as a Root, or returns the existing registration.
///
/// Idempotent and safe to run from many processes at once: exactly one
/// concurrent caller gets [`Registration::Created`].
///
/// # Errors
///
/// [`graft_root::RootError::NoCommits`] (as [`StoreError::Root`]) for an
/// empty repository, plus store errors.
pub fn register(home: &GraftHome, repo: &Repo) -> Result<(RootRecord, Store, Registration)> {
    if let Some((record, store)) = find_root(home, repo)? {
        return Ok((record, store, Registration::Existing));
    }
    // Registering from inside a worktree of a Root, or an adopted graft, is
    // that Root again, not a new one (ADR 0051).
    if let Some((record, store)) =
        find_by_common_dir(home, repo)?
            .or(find_adopted(home, repo.workdir())?.map(|found| (found.record, found.store)))
    {
        return Ok((record, store, Registration::Existing));
    }
    let (id, first_commit) = repo.derive_root_id()?;
    let record = RootRecord {
        id,
        path: repo.workdir().to_owned(),
        first_commit,
        registered_at: Timestamp::now(),
    };
    let (store, registration) = Store::create(&home.root_dir(&id), &record)?;
    // A concurrent registration may have won with an earlier timestamp.
    let record = store.root()?;
    Ok((record, store, registration))
}

/// A Root found from a path, which may be inside one of its grafts.
#[derive(Debug)]
pub struct Located {
    /// The Root's record.
    pub record: RootRecord,
    /// Its open database.
    pub store: Store,
    /// Root's repository.
    pub repo: Repo,
    /// The graft `start` was inside, if any.
    pub inside_graft: Option<GraftName>,
}

/// Finds the Root for `start`: either the repository containing it, or, when
/// `start` is inside a graft under `$GRAFT_HOME/roots/<id>/mounts/<name>`,
/// the Root that graft belongs to. A graft's own repository is never
/// mistaken for a Root. When `start` is in no repository at all (a parent
/// directory such as `/workspace` holding `/workspace/repo`), the one
/// registered Root below it is used.
///
/// # Errors
///
/// [`StoreError::NotRegistered`] if the repository is not a Root,
/// [`StoreError::NoRepositoryHere`] if `start` is in no repository and none
/// is registered below it, [`StoreError::AmbiguousRoot`] if `start` is in no
/// repository and several Roots are registered below it, plus repository and
/// store errors.
pub fn locate(home: &GraftHome, start: &Path) -> Result<Located> {
    let start = start.canonicalize().map_err(|source| StoreError::Io {
        action: "resolving",
        path: start.to_owned(),
        source,
    })?;
    if let Ok(roots) = home.roots_dir().canonicalize()
        && let Ok(rest) = start.strip_prefix(&roots)
    {
        let mut parts = rest
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned());
        if let Some(id) = parts.next().and_then(|p| p.parse::<RootId>().ok()) {
            let store = Store::open(&home.root_dir(&id))?;
            let record = store.root()?;
            let repo = Repo::discover(&record.path)?;
            let inside_graft = match (parts.next().as_deref(), parts.next()) {
                (Some("mounts"), Some(name)) => name.parse().ok(),
                _ => None,
            };
            return Ok(Located {
                record,
                store,
                repo,
                inside_graft,
            });
        }
    }
    let repo = match Repo::discover(&start) {
        Ok(repo) => repo,
        Err(graft_root::RootError::NotARepository { .. }) => {
            if let Some(found) = find_adopted(home, &start)? {
                return Ok(found);
            }
            if let Some(found) = locate_below(home, &start)? {
                return Ok(found);
            }
            return Err(StoreError::NoRepositoryHere {
                path: start,
                roots: list_roots(home)?
                    .into_iter()
                    .map(|(record, _)| record.path)
                    .collect(),
            });
        }
        Err(e) => return Err(e.into()),
    };
    if let Some((record, store)) = find_root(home, &repo)? {
        return Ok(Located {
            record,
            store,
            repo,
            inside_graft: None,
        });
    }
    // A worktree of a Root, or an adopted graft's own repository.
    if let Some((record, store)) = find_by_common_dir(home, &repo)? {
        let inside_graft = adopted_containing(&store, &start)?;
        let root_repo = Repo::discover(&record.path)?;
        return Ok(Located {
            record,
            store,
            repo: root_repo,
            inside_graft,
        });
    }
    if let Some(found) = find_adopted(home, &start)? {
        return Ok(found);
    }
    // A Root this build cannot open is still this repository's Root: saying
    // so beats sending the user to `graft init` (ADR 0079).
    if let Some(e) = unreadable_root(home, &repo) {
        return Err(e);
    }
    let roots = list_roots(home)?;
    Err(StoreError::NotRegistered {
        path: repo.workdir().to_owned(),
        adoptable: root_reading_objects(&repo, &roots),
        shares_history_with: root_sharing_history(&repo, &roots),
    })
}

/// A graft found by name in some Root, whether or not it is near `start`.
#[derive(Debug)]
pub struct NamedGraft {
    /// The Root the graft belongs to.
    pub located: Located,
    /// The graft itself, in any state.
    pub graft: GraftRecord,
}

/// Every registered Root holding a graft named `name`, in any state.
///
/// Graft names are unique per Root, not across the registry, so the result
/// has one entry per Root that uses the name: empty when no Root does, and
/// more than one when several do, which the caller reports as ambiguous
/// rather than picking one (ADR 0075). Roots whose recorded path no longer
/// holds a repository are skipped: their grafts cannot be read or run.
///
/// # Errors
///
/// As for [`list_roots`], plus store and repository errors for the Roots
/// that hold a graft of that name.
pub fn grafts_named(home: &GraftHome, name: &GraftName) -> Result<Vec<NamedGraft>> {
    named(home, name, false)
}

/// Every registered Root holding a pruned record for `name`: the trace of a
/// prune that was interrupted after it marked the record, which the next
/// `graft prune` finishes.
///
/// # Errors
///
/// As for [`grafts_named`].
pub fn pruned_grafts_named(home: &GraftHome, name: &GraftName) -> Result<Vec<NamedGraft>> {
    named(home, name, true)
}

fn named(home: &GraftHome, name: &GraftName, pruned: bool) -> Result<Vec<NamedGraft>> {
    let mut found = Vec::new();
    for (record, store) in list_roots(home)? {
        let graft = if pruned {
            store.pruned_graft(name)?
        } else {
            store.graft(name)?
        };
        let Some(graft) = graft else {
            continue;
        };
        let repo = match Repo::discover(&record.path) {
            Ok(repo) => repo,
            Err(e) => {
                tracing::warn!(root = %record.path.display(), name = %name, error = %e, "Root holding this graft name cannot be read; skipping");
                continue;
            }
        };
        found.push(NamedGraft {
            located: Located {
                record,
                store,
                repo,
                inside_graft: None,
            },
            graft,
        });
    }
    Ok(found)
}

/// Where a Root's recorded path stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathState {
    /// The repository the Root was registered from, still holding its first
    /// commit.
    Present,
    /// A repository, but not that one: the Root's repository moved away and
    /// another took its place at the path.
    Replaced,
    /// No repository: the checkout was removed, or is no longer a checkout.
    Missing,
}

impl PathState {
    /// The word for people and JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Replaced => "replaced",
            Self::Missing => "missing",
        }
    }
}

/// What the directory `record` names holds now.
#[must_use]
pub fn path_state(record: &RootRecord) -> PathState {
    match Repo::discover(&record.path) {
        Ok(repo) if repo.has_commit(&record.first_commit) => PathState::Present,
        Ok(_) => PathState::Replaced,
        Err(_) => PathState::Missing,
    }
}

/// Why a Root is taken to be the same repository as another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sameness {
    /// A checkout of the same repository: both have the same git common
    /// directory.
    SameGitDir,
    /// Its recorded path no longer holds it and it shares the first commit:
    /// the checkout it was registered from was removed, or the repository
    /// moved, and the repository was registered again elsewhere (ADR 0074).
    LeftBehind,
}

impl Sameness {
    /// The reason, for people.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SameGitDir => "a checkout of this repository",
            Self::LeftBehind => "the checkout it was registered from is gone",
        }
    }
}

/// Another registered Root for the same repository as the one being used.
///
/// Two Roots for one repository cannot integrate each other's deltas and
/// keep the repository's files twice over, so commands that find one say so
/// and `graft forget` removes the record a second one left (ADR 0074).
#[derive(Debug)]
pub struct SecondRoot {
    /// Its record.
    pub record: RootRecord,
    /// Where its recorded path stands now.
    pub path: PathState,
    /// Why it is the same repository.
    pub why: Sameness,
}

/// The Roots other than `this` that are the same repository as `repo`.
///
/// A Root is the same repository when its path is a checkout with the same
/// git common directory (a worktree of it, or the Root itself when `repo` is
/// the worktree), or when its path no longer holds the repository and it
/// shares `repo`'s first commit — which is what a Root registered from a
/// checkout that was removed leaves behind. A clone shares objects but has
/// its own common directory, so it is not another Root for this repository.
///
/// # Errors
///
/// As for [`list_roots`].
pub fn second_roots(home: &GraftHome, repo: &Repo, this: RootId) -> Result<Vec<SecondRoot>> {
    let common = repo.common_dir().canonicalize().ok();
    let mut found = Vec::new();
    for (record, _store) in list_roots(home)? {
        if record.id == this {
            continue;
        }
        match Repo::discover(&record.path) {
            Ok(candidate) => {
                if common.is_some()
                    && candidate.common_dir().canonicalize().ok() == common
                    && repo.has_commit(&record.first_commit)
                {
                    found.push(SecondRoot {
                        record,
                        path: PathState::Present,
                        why: Sameness::SameGitDir,
                    });
                }
            }
            Err(_) if repo.has_commit(&record.first_commit) => found.push(SecondRoot {
                record,
                path: PathState::Missing,
                why: Sameness::LeftBehind,
            }),
            Err(_) => {}
        }
    }
    found.sort_by(|a, b| (&a.record.path, a.record.id).cmp(&(&b.record.path, b.record.id)));
    Ok(found)
}

/// Why the Root of `repo` cannot be read, when a Root under `home` records
/// this repository's path but is written by a newer Graft. Read-only: it
/// never migrates the database it describes.
fn unreadable_root(home: &GraftHome, repo: &Repo) -> Option<StoreError> {
    let workdir = repo.workdir();
    crate::inspect_roots(home)
        .ok()?
        .into_iter()
        .find(|r| r.path.as_deref() == Some(workdir) && r.standing() == Some(Standing::Newer))
        .and_then(|r| {
            Some(StoreError::SchemaTooNew {
                path: r.database(),
                found: r.found?,
                supported: SCHEMA_VERSION,
                written_by: r.writer.map(|w| w.version),
            })
        })
}

/// The Root whose repository shares `repo`'s git directory: the one `repo`
/// is a linked worktree of (ADR 0051).
fn find_by_common_dir(home: &GraftHome, repo: &Repo) -> Result<Option<(RootRecord, Store)>> {
    let Ok(common) = repo.common_dir().canonicalize() else {
        return Ok(None);
    };
    let mut found = None;
    for (record, store) in list_roots(home)? {
        let Ok(candidate) = Repo::discover(&record.path) else {
            continue;
        };
        if candidate.common_dir().canonicalize().ok().as_deref() != Some(common.as_path())
            || !repo.has_commit(&record.first_commit)
        {
            continue;
        }
        if found
            .as_ref()
            .is_none_or(|(best, _): &(RootRecord, Store)| {
                best.registered_at <= record.registered_at
            })
        {
            found = Some((record, store));
        }
    }
    Ok(found)
}

/// A registered Root whose object store `repo` reads, so the directory can
/// be adopted as a graft of it where it is: a worktree of that Root, or a
/// checkout listing its objects in `objects/info/alternates`.
fn root_reading_objects(repo: &Repo, roots: &[(RootRecord, Store)]) -> Option<PathBuf> {
    let common = repo.common_dir().canonicalize().ok()?;
    let objects = common.join("objects");
    let alternates: Vec<PathBuf> = std::fs::read_to_string(objects.join("info/alternates"))
        .map(|text| {
            text.lines()
                .map(|line| {
                    let line = PathBuf::from(line.trim());
                    if line.is_absolute() {
                        line
                    } else {
                        objects.join(line)
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    roots.iter().find_map(|(record, _)| {
        let other = Repo::discover(&record.path).ok()?;
        let other_common = other.common_dir().canonicalize().ok()?;
        if other_common == common {
            return Some(record.path.clone());
        }
        let other_objects = other_common.join("objects").canonicalize().ok()?;
        alternates
            .iter()
            .any(|line| line.canonicalize().ok().as_deref() == Some(other_objects.as_path()))
            .then(|| record.path.clone())
    })
}

/// A registered Root whose first commit `repo` contains: the same project
/// registered once already, under a path that has moved or been copied.
fn root_sharing_history(repo: &Repo, roots: &[(RootRecord, Store)]) -> Option<PathBuf> {
    roots
        .iter()
        .find(|(record, _)| repo.has_commit(&record.first_commit))
        .map(|(record, _)| record.path.clone())
}

/// The adopted graft of `store` whose directory holds `path`, if any.
fn adopted_containing(store: &Store, path: &Path) -> Result<Option<GraftName>> {
    Ok(store
        .adopted()?
        .into_iter()
        .find(|g| {
            g.workdir
                .as_deref()
                .is_some_and(|dir| path.starts_with(dir))
        })
        .map(|g| g.name))
}

/// The Root and adopted graft `start` is inside, for a directory that
/// holds no repository of a Root: an adopted copy, whose graft repository
/// belongs to itself.
fn find_adopted(home: &GraftHome, start: &Path) -> Result<Option<Located>> {
    for (record, store) in list_roots(home)? {
        for graft in store.adopted()? {
            let Some(dir) = graft.workdir.clone() else {
                continue;
            };
            if !start.starts_with(&dir) {
                continue;
            }
            let repo = Repo::discover(&record.path)?;
            return Ok(Some(Located {
                record,
                store,
                repo,
                inside_graft: Some(graft.name),
            }));
        }
    }
    Ok(None)
}

/// The one registered Root whose working tree is below `dir` (canonical),
/// for a `dir` that is in no repository. `None` if there is none.
fn locate_below(home: &GraftHome, dir: &Path) -> Result<Option<Located>> {
    let mut candidates: Vec<_> = list_roots(home)?
        .into_iter()
        .map(|(record, _)| record.path)
        .filter(|path| path.starts_with(dir) && path.is_dir())
        .collect();
    candidates.dedup();
    match candidates.as_slice() {
        [] => Ok(None),
        [only] => {
            let repo = Repo::discover(only)?;
            let Some((record, store)) = find_root(home, &repo)? else {
                return Ok(None);
            };
            Ok(Some(Located {
                record,
                store,
                repo,
                inside_graft: None,
            }))
        }
        _ => Err(StoreError::AmbiguousRoot {
            path: dir.to_owned(),
            candidates,
        }),
    }
}
