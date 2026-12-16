//! Store errors.

use std::path::PathBuf;

use graft_core::{GraftId, GraftName, GraftState, RingLabel, RootId};

/// Errors from the metadata store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// SQLite reported an error for the database at `path`.
    #[error("database {}: {source}", path.display())]
    Sqlite {
        /// The database file.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: rusqlite::Error,
    },

    /// A filesystem operation failed.
    #[error("{action} {}: {source}", path.display())]
    Io {
        /// What was being attempted.
        action: &'static str,
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },

    /// The database was written by a newer Graft.
    #[error(
        "database {} has schema v{found}{}, but this graft ({version}) reads up to v{supported}; \
         migrations are one-way, so upgrade graft to open this Root",
        path.display(),
        written_by.as_ref().map(|w| format!(", written by graft {w}")).unwrap_or_default(),
        version = env!("CARGO_PKG_VERSION"),
    )]
    SchemaTooNew {
        /// The database file.
        path: PathBuf,
        /// The schema version found.
        found: u32,
        /// The newest version this build understands.
        supported: u32,
        /// The graft version recorded as last opening the Root, if any.
        written_by: Option<String>,
    },

    /// The database exists but has no Root registered in it.
    #[error("database {} has no Root registered", path.display())]
    NotInitialised {
        /// The database file.
        path: PathBuf,
    },

    /// The database directory belongs to a different Root.
    #[error("database {} belongs to Root {found}, expected {expected}", path.display())]
    RootMismatch {
        /// The database file.
        path: PathBuf,
        /// The Root that was being registered or opened.
        expected: RootId,
        /// The Root recorded in the database.
        found: RootId,
    },

    /// The repository has not been registered with `graft init`.
    #[error("{} is not registered as a Root; run `graft init` first", path.display())]
    NotRegistered {
        /// The repository's working tree.
        path: PathBuf,
    },

    /// The path is outside any git repository but holds several registered
    /// Roots, so which one is meant is ambiguous.
    #[error(
        "{} is not in a git repository and holds {} registered Roots:\n{}\nrun graft inside one of them, or pick one with `graft --root <path>`",
        path.display(),
        candidates.len(),
        candidates.iter().map(|c| format!("  {}", c.display())).collect::<Vec<_>>().join("\n")
    )]
    AmbiguousRoot {
        /// The directory graft was run from.
        path: PathBuf,
        /// The working trees of the Roots below it, sorted.
        candidates: Vec<PathBuf>,
    },

    /// A live graft already uses this name.
    #[error("a graft named {name} already exists")]
    NameTaken {
        /// The contested name.
        name: GraftName,
    },

    /// The layer is still referenced by a graft.
    #[error("layer {key} is in use by {refs} graft(s)")]
    LayerInUse {
        /// The layer.
        key: graft_core::LayerKey,
        /// How many grafts reference it.
        refs: u64,
    },

    /// The graft already has a ring with this label.
    #[error("graft {graft} already has a ring named {label}")]
    RingTaken {
        /// The graft.
        graft: GraftName,
        /// The contested label.
        label: RingLabel,
    },

    /// The graft has no ring with this label.
    #[error("graft {graft} has no ring named {label}; see `graft ring {graft} --list`")]
    NoSuchRing {
        /// The graft.
        graft: GraftName,
        /// The missing label.
        label: RingLabel,
    },

    /// The graft has files open for writing that are not journaled yet.
    #[error("graft {graft} has {files} file(s) still open for writing; close them and retry")]
    StillWriting {
        /// The graft.
        graft: GraftName,
        /// How many staged files it has.
        files: u64,
    },

    /// The ring was taken before the graft's last rebase, over another base.
    #[error(
        "ring {label} of graft {graft} predates its last rebase, so it cannot be restored over the new base"
    )]
    RingBeforeRebase {
        /// The graft.
        graft: GraftName,
        /// The ring.
        label: RingLabel,
    },

    /// No graft has this ID.
    #[error("no graft with id {id}")]
    NoSuchGraft {
        /// The missing ID.
        id: GraftId,
    },

    /// The requested state change is not allowed.
    #[error("graft {name} cannot change from {from} to {to}")]
    InvalidTransition {
        /// The graft.
        name: GraftName,
        /// Its current state.
        from: GraftState,
        /// The requested state.
        to: GraftState,
    },

    /// A row contains a value this build cannot decode.
    #[error("database {} is corrupt: {detail}", path.display())]
    Corrupt {
        /// The database file.
        path: PathBuf,
        /// What was wrong.
        detail: String,
    },

    /// An error from `graft-core`, such as failing to generate an ID.
    #[error(transparent)]
    Core(#[from] graft_core::GraftError),

    /// An error reading the repository.
    #[error(transparent)]
    Root(#[from] graft_root::RootError),
}

/// Result alias using [`StoreError`].
pub type Result<T, E = StoreError> = std::result::Result<T, E>;
