//! Durable state for Graft.
//!
//! Each Root has one SQLite database, `$GRAFT_HOME/roots/<root-id>/graft.db`,
//! opened in WAL mode so readers never block the writer and concurrent
//! `graft` processes are safe. It holds:
//!
//! - `roots`: the single Root this database belongs to;
//! - `grafts`: one record per graft (name, ID, base commit, state, times);
//! - `op_log`: the append-only journal of graft writes (created in schema
//!   v1, written from the delta store phase on);
//! - `layers`, `layer_refs`: the layer cache's contents and which grafts use
//!   them; `trusted_commands`: layer commands approved with `graft trust`
//!   (schema v2, ADR 0004).
//!
//! The schema is versioned with `PRAGMA user_version` and migrated on open;
//! see [`SCHEMA_VERSION`] and `docs/on-disk-format.md`.
//!
//! [`registry`] finds and registers Roots for a repository.
//!
//! [`delta`] models a graft's delta and op log; [`Store::record`] journals
//! each operation with the delta rows it changed, and [`blobs`] stores
//! delta file contents by hash (ADR 0008).

#![forbid(unsafe_code)]

pub mod blobs;
mod claims;
pub mod delta;
mod error;
pub mod inspect;
mod journal;
mod queue;
mod radar;
mod rebase;
pub mod registry;
mod resources;
mod rings;
mod schema;
pub mod writer;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use graft_core::{
    BackendKind, CommandHash, CommitId, GraftId, GraftKind, GraftName, GraftState, LayerKey,
    RootId, Timestamp,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};

pub use claims::{AdmissionRow, ClaimRow, NewClaim};
pub use error::{Result, StoreError};
pub use inspect::{GraftSummary, RootSchema, Standing, inspect, inspect_grafts, inspect_roots};
pub use journal::{Journaled, Staged, StagedChange};
pub use queue::{Integration, IntegrationState};
pub use radar::{CheckOutcome, RadarCheck};
pub use resources::{Resource, ResourceKind};
pub use rings::{Rewound, Ring};
pub use schema::SCHEMA_VERSION;
pub use writer::Writer;

/// File name of the metadata database inside a Root's directory.
pub const DB_FILE_NAME: &str = "graft.db";

/// How long a connection waits for another process's write lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// The Root a database belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootRecord {
    /// The Root's ID; also its directory name under `$GRAFT_HOME/roots/`.
    pub id: RootId,
    /// Canonical path of the working tree's top level.
    pub path: PathBuf,
    /// The first commit, as defined by `graft_root::Repo::first_commit`.
    pub first_commit: CommitId,
    /// When the Root was registered.
    pub registered_at: Timestamp,
}

/// Whether registering a Root created it or found it already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    /// This call registered the Root.
    Created,
    /// The Root was already registered; nothing changed.
    Existing,
}

/// One graft's metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraftRecord {
    /// Stable ID.
    pub id: GraftId,
    /// Name, unique among the Root's grafts that are not pruned.
    pub name: GraftName,
    /// The commit the graft was created from.
    pub base_commit: CommitId,
    /// Lifecycle state.
    pub state: GraftState,
    /// The filesystem backend that materialises it.
    pub backend: BackendKind,
    /// When the graft was created.
    pub created_at: Timestamp,
    /// When its record last changed.
    pub updated_at: Timestamp,
    /// The graft it was budded from, if any (ADR 0013).
    pub budded_from: Option<GraftId>,
    /// The blueprint it was created with, if any (ADR 0015).
    pub blueprint: Option<String>,
    /// An adopted graft's working tree, where `graft adopt` found it; `None`
    /// for a graft whose working tree graft created under its mounts
    /// directory (ADR 0051).
    pub workdir: Option<PathBuf>,
    /// The ref the graft was based on, as `graft new` was told to read it:
    /// the branch Root's HEAD was on, the `--from` ref, or `[new] from`
    /// (ADR 0073). `None` for grafts recorded before schema v12 and for a
    /// graft whose base a rebase or reopen moved.
    pub base_ref: Option<String>,
    /// Whether this is an agent's workspace or a read-only view of one
    /// revision (ADR 0081).
    pub kind: GraftKind,
    /// A ref graft's revision as it was typed (`origin/main`); `None` for a
    /// graft, which is created from a resolved base instead.
    pub reference: Option<String>,
    /// Git-ignored directories of Root's working tree a ref graft serves
    /// read-only, relative to the repository top.
    pub overlays: Vec<PathBuf>,
}

impl GraftRecord {
    /// Whether this workspace is a read-only view of one revision, which no
    /// command may write to, claim in, or land (ADR 0081).
    #[must_use]
    pub fn is_ref(&self) -> bool {
        self.kind.is_ref()
    }
}

/// A layer recorded in the layer cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRecord {
    /// The layer's key; its directory name in the cache.
    pub key: LayerKey,
    /// Its path in a graft.
    pub path: PathBuf,
    /// The command that built it.
    pub build: String,
    /// When it was built.
    pub built_at: Timestamp,
    /// How many grafts reference it.
    pub refs: u64,
}

/// An open metadata database for one Root.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    path: PathBuf,
    upgraded: Option<SchemaUpgrade>,
}

/// What opening a Root migrated, for a caller that should warn about it.
#[derive(Debug)]
struct SchemaUpgrade {
    /// The version the database was at.
    from: u32,
    /// The graft recorded as having opened it before this one.
    written_by: Option<String>,
}

/// Creates `dir` and missing parents, readable only by the current user.
fn create_private_dir(dir: &Path) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(|source| StoreError::Io {
        action: "creating",
        path: dir.to_owned(),
        source,
    })
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

impl Store {
    /// Path of the database inside a Root directory.
    #[must_use]
    pub fn db_path(root_dir: &Path) -> PathBuf {
        root_dir.join(DB_FILE_NAME)
    }

    /// Creates (or reuses) the database in `root_dir` and records `root` in
    /// it. Safe to call from many processes at once: exactly one of them
    /// gets [`Registration::Created`].
    ///
    /// # Errors
    ///
    /// [`StoreError::RootMismatch`] if the database already belongs to a
    /// different Root, plus I/O and SQLite errors.
    pub fn create(root_dir: &Path, root: &RootRecord) -> Result<(Self, Registration)> {
        create_private_dir(root_dir)?;
        let path = Self::db_path(root_dir);
        let conn = Connection::open(&path).map_err(|source| StoreError::Sqlite {
            path: path.clone(),
            source,
        })?;
        let store = Self::configure(conn, path)?;
        let inserted = store
            .conn
            .execute(
                "INSERT INTO roots (singleton, root_id, path, first_commit, registered_at)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (singleton) DO NOTHING",
                (
                    root.id.to_string(),
                    graft_core::path_to_bytes(&root.path),
                    root.first_commit.as_str(),
                    root.registered_at.as_millis(),
                ),
            )
            .map_err(|e| store.sql(e))?;
        let existing = store.root()?;
        if existing.id != root.id {
            return Err(StoreError::RootMismatch {
                path: store.path.clone(),
                expected: root.id,
                found: existing.id,
            });
        }
        let registration = if inserted == 1 {
            Registration::Created
        } else {
            Registration::Existing
        };
        Ok((store, registration))
    }

    /// Opens the existing database in `root_dir`, migrating it if needed.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] with `NotFound` if there is no database,
    /// [`StoreError::SchemaTooNew`] if a newer Graft wrote it, plus SQLite
    /// errors.
    pub fn open(root_dir: &Path) -> Result<Self> {
        let path = Self::db_path(root_dir);
        if !path.is_file() {
            return Err(StoreError::Io {
                action: "opening",
                path,
                source: std::io::ErrorKind::NotFound.into(),
            });
        }
        let flags = OpenFlags::default().difference(OpenFlags::SQLITE_OPEN_CREATE);
        let conn =
            Connection::open_with_flags(&path, flags).map_err(|source| StoreError::Sqlite {
                path: path.clone(),
                source,
            })?;
        Self::configure(conn, path)
    }

    fn configure(conn: Connection, path: PathBuf) -> Result<Self> {
        let mut store = Self {
            conn,
            path,
            upgraded: None,
        };
        store
            .conn
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(|e| store.sql(e))?;
        store.enable_wal()?;
        store
            .conn
            .pragma_update(None, "foreign_keys", true)
            .map_err(|e| store.sql(e))?;
        // Safe with WAL: a crash may lose the last commits but never
        // corrupts the database.
        store
            .conn
            .pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| store.sql(e))?;
        match schema::migrate(&mut store.conn) {
            Ok(schema::Migrated::UpToDate) => {}
            Ok(schema::Migrated::Upgraded { from }) => {
                tracing::debug!(path = %store.path.display(), from, to = SCHEMA_VERSION, "migrated schema");
                // A database this call created is new, not migrated.
                if from > 0 {
                    store.upgraded = Some(SchemaUpgrade {
                        from,
                        written_by: writer::read(store.root_dir()).map(|w| w.version),
                    });
                }
            }
            Err(schema::MigrateError::TooNew(found)) => {
                return Err(StoreError::SchemaTooNew {
                    path: store.path.clone(),
                    found,
                    supported: SCHEMA_VERSION,
                    written_by: writer::read(store.root_dir()).map(|w| w.version),
                });
            }
            Err(schema::MigrateError::Sqlite(e)) => return Err(store.sql(e)),
        }
        writer::record(store.root_dir());
        Ok(store)
    }

    /// Switches to WAL. Changing the journal mode needs an exclusive lock and
    /// SQLite does not apply the busy timeout to it, so retry while another
    /// process holds the database.
    fn enable_wal(&self) -> Result<()> {
        let deadline = Instant::now() + BUSY_TIMEOUT;
        loop {
            let result: rusqlite::Result<String> =
                self.conn
                    .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0));
            match result {
                Ok(mode) if mode.eq_ignore_ascii_case("wal") => return Ok(()),
                Ok(mode) => {
                    return Err(StoreError::Corrupt {
                        path: self.path.clone(),
                        detail: format!("could not enable WAL; journal mode is {mode}"),
                    });
                }
                Err(e) if is_busy(&e) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(self.sql(e)),
            }
        }
    }

    fn sql(&self, source: rusqlite::Error) -> StoreError {
        StoreError::Sqlite {
            path: self.path.clone(),
            source,
        }
    }

    fn corrupt(&self, detail: impl Into<String>) -> StoreError {
        StoreError::Corrupt {
            path: self.path.clone(),
            detail: detail.into(),
        }
    }

    /// Path of the database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The Root's directory, `$GRAFT_HOME/roots/<root-id>`.
    #[must_use]
    pub fn root_dir(&self) -> &Path {
        self.path.parent().unwrap_or(&self.path)
    }

    /// What this open migrated, when it migrated: the schema version the
    /// database was at, and the graft recorded as having written it before.
    /// Migrations are one-way, so a caller that gets `Some` here is the one
    /// that made the Root unreadable to older grafts (ADR 0079).
    #[must_use]
    pub fn schema_upgraded(&self) -> Option<(u32, Option<&str>)> {
        self.upgraded
            .as_ref()
            .map(|u| (u.from, u.written_by.as_deref()))
    }

    /// The schema version of the open database.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn schema_version(&self) -> Result<u32> {
        schema::user_version(&self.conn).map_err(|e| self.sql(e))
    }

    /// Runs SQLite's `integrity_check` and returns the problems found; an
    /// empty list means the database is sound.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn integrity_check(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("PRAGMA integrity_check")
            .map_err(|e| self.sql(e))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| self.sql(e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| self.sql(e))?;
        Ok(rows.into_iter().filter(|r| r != "ok").collect())
    }

    /// The Root this database belongs to.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotInitialised`] if no Root has been recorded yet.
    pub fn root(&self) -> Result<RootRecord> {
        let row = self
            .conn
            .query_row(
                "SELECT root_id, path, first_commit, registered_at FROM roots",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| self.sql(e))?;
        let Some((id, path, first_commit, registered_at)) = row else {
            return Err(StoreError::NotInitialised {
                path: self.path.clone(),
            });
        };
        Ok(RootRecord {
            id: id
                .parse()
                .map_err(|e| self.corrupt(format!("roots.root_id: {e}")))?,
            path: graft_core::path_from_bytes(path),
            first_commit: first_commit
                .parse()
                .map_err(|e| self.corrupt(format!("roots.first_commit: {e}")))?,
            registered_at: Timestamp::from_millis(registered_at),
        })
    }

    /// Records a new graft in state [`GraftState::Created`].
    ///
    /// # Errors
    ///
    /// [`StoreError::NameTaken`] if a graft that is not pruned already has
    /// `name`.
    pub fn create_graft(
        &mut self,
        name: &GraftName,
        base_commit: &CommitId,
        backend: BackendKind,
    ) -> Result<GraftRecord> {
        self.create_graft_with_id(GraftId::random()?, name, base_commit, backend)
    }

    /// As [`Store::create_graft`], with a given ID.
    ///
    /// # Errors
    ///
    /// As for [`Store::create_graft`]; SQLite errors if the ID is taken.
    pub fn create_graft_with_id(
        &mut self,
        id: GraftId,
        name: &GraftName,
        base_commit: &CommitId,
        backend: BackendKind,
    ) -> Result<GraftRecord> {
        let now = Timestamp::now();
        let record = GraftRecord {
            id,
            name: name.clone(),
            base_commit: base_commit.clone(),
            state: GraftState::Created,
            backend,
            created_at: now,
            updated_at: now,
            budded_from: None,
            blueprint: None,
            workdir: None,
            base_ref: None,
            kind: GraftKind::Graft,
            reference: None,
            overlays: Vec::new(),
        };
        let result = self.conn.execute(
            "INSERT INTO grafts (graft_id, name, base_commit, state, created_at, updated_at, backend)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            (
                record.id.to_string(),
                record.name.as_str(),
                record.base_commit.as_str(),
                record.state.as_str(),
                now.as_millis(),
                now.as_millis(),
                record.backend.as_str(),
            ),
        );
        match result {
            Ok(_) => Ok(record),
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
                    && self.graft(name)?.is_some() =>
            {
                Err(StoreError::NameTaken { name: name.clone() })
            }
            Err(e) => Err(self.sql(e)),
        }
    }

    /// Records a ref graft: a read-only view of `base_commit`, the revision
    /// `reference` resolved to, with `overlays` (repository-relative
    /// directories of Root's working tree) served read-only too (ADR 0081).
    ///
    /// A ref graft is `Live`: its tree only has to be mounted to exist. It
    /// is not a live *workspace*, and no command that changes a graft
    /// accepts one.
    ///
    /// # Errors
    ///
    /// [`StoreError::NameTaken`] if a graft that is not pruned has `name`,
    /// plus SQLite errors.
    pub fn create_ref_graft(
        &mut self,
        name: &GraftName,
        base_commit: &CommitId,
        backend: BackendKind,
        reference: &str,
        overlays: &[PathBuf],
    ) -> Result<GraftRecord> {
        let now = Timestamp::now();
        let record = GraftRecord {
            id: GraftId::random()?,
            name: name.clone(),
            base_commit: base_commit.clone(),
            state: GraftState::Live,
            backend,
            created_at: now,
            updated_at: now,
            budded_from: None,
            blueprint: None,
            workdir: None,
            base_ref: Some(reference.to_owned()),
            kind: GraftKind::Ref,
            reference: Some(reference.to_owned()),
            overlays: overlays.to_vec(),
        };
        let joined: Option<Vec<u8>> = (!overlays.is_empty()).then(|| {
            overlays
                .iter()
                .flat_map(|p| {
                    graft_core::path_to_bytes(p)
                        .into_iter()
                        .chain(std::iter::once(0))
                })
                .collect()
        });
        let result = self.conn.execute(
            "INSERT INTO grafts (graft_id, name, base_commit, state, created_at, updated_at, backend, kind, ref, overlays, base_ref)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            (
                record.id.to_string(),
                record.name.as_str(),
                record.base_commit.as_str(),
                record.state.as_str(),
                now.as_millis(),
                now.as_millis(),
                record.backend.as_str(),
                record.kind.as_str(),
                reference,
                joined,
                record.base_ref.as_deref(),
            ),
        );
        match result {
            Ok(_) => Ok(record),
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
                    && self.graft(name)?.is_some() =>
            {
                Err(StoreError::NameTaken { name: name.clone() })
            }
            Err(e) => Err(self.sql(e)),
        }
    }

    /// Records an adopted graft: an existing working tree at `workdir`,
    /// registered where it already is rather than created under this Root's
    /// mounts directory (ADR 0051). It is `Live` from the start, because its
    /// files exist.
    ///
    /// # Errors
    ///
    /// [`StoreError::NameTaken`] if a graft that is not pruned has `name`,
    /// plus SQLite errors.
    pub fn adopt_graft(
        &mut self,
        name: &GraftName,
        base_commit: &CommitId,
        workdir: &Path,
    ) -> Result<GraftRecord> {
        let now = Timestamp::now();
        let record = GraftRecord {
            id: GraftId::random()?,
            name: name.clone(),
            base_commit: base_commit.clone(),
            state: GraftState::Live,
            backend: BackendKind::Reflink,
            created_at: now,
            updated_at: now,
            budded_from: None,
            blueprint: None,
            workdir: Some(workdir.to_owned()),
            base_ref: None,
            kind: GraftKind::Graft,
            reference: None,
            overlays: Vec::new(),
        };
        let result = self.conn.execute(
            "INSERT INTO grafts (graft_id, name, base_commit, state, created_at, updated_at, backend, workdir)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            (
                record.id.to_string(),
                record.name.as_str(),
                record.base_commit.as_str(),
                record.state.as_str(),
                now.as_millis(),
                now.as_millis(),
                record.backend.as_str(),
                record.workdir.as_ref().map(|p| graft_core::path_to_bytes(p)),
            ),
        );
        match result {
            Ok(_) => Ok(record),
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
                    && self.graft(name)?.is_some() =>
            {
                Err(StoreError::NameTaken { name: name.clone() })
            }
            Err(e) => Err(self.sql(e)),
        }
    }

    /// Every graft that is not pruned and lives in an adopted directory,
    /// oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn adopted(&self) -> Result<Vec<GraftRecord>> {
        self.query_grafts("WHERE state <> 'pruned' AND workdir IS NOT NULL", [])
    }

    const GRAFT_COLUMNS: &'static str = "graft_id, name, base_commit, state, created_at, updated_at, backend, budded_from, blueprint, workdir, base_ref, kind, ref, overlays";

    fn decode_graft(&self, row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<GraftRecord>> {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let base: String = row.get(2)?;
        let state: String = row.get(3)?;
        let created_at: i64 = row.get(4)?;
        let updated_at: i64 = row.get(5)?;
        let backend: String = row.get(6)?;
        let budded_from: Option<String> = row.get(7)?;
        let blueprint: Option<String> = row.get(8)?;
        let workdir: Option<Vec<u8>> = row.get(9)?;
        let base_ref: Option<String> = row.get(10)?;
        let kind: String = row.get(11)?;
        let reference: Option<String> = row.get(12)?;
        let overlays: Option<Vec<u8>> = row.get(13)?;
        Ok((|| {
            Ok(GraftRecord {
                id: id
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.graft_id: {e}")))?,
                name: name
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.name: {e}")))?,
                base_commit: base
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.base_commit: {e}")))?,
                state: state
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.state: {e}")))?,
                backend: backend
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.backend: {e}")))?,
                created_at: Timestamp::from_millis(created_at),
                updated_at: Timestamp::from_millis(updated_at),
                budded_from: budded_from
                    .map(|b| b.parse())
                    .transpose()
                    .map_err(|e| self.corrupt(format!("grafts.budded_from: {e}")))?,
                blueprint,
                workdir: workdir.map(graft_core::path_from_bytes),
                base_ref,
                kind: kind
                    .parse()
                    .map_err(|e| self.corrupt(format!("grafts.kind: {e}")))?,
                reference,
                overlays: overlays
                    .map(|bytes| {
                        bytes
                            .split(|b| *b == 0)
                            .filter(|p| !p.is_empty())
                            .map(|p| graft_core::path_from_bytes(p.to_vec()))
                            .collect()
                    })
                    .unwrap_or_default(),
            })
        })())
    }

    fn query_grafts(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<GraftRecord>> {
        let sql = format!(
            "SELECT {} FROM grafts {filter} ORDER BY created_at, name",
            Self::GRAFT_COLUMNS
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|e| self.sql(e))?;
        let rows = stmt
            .query_map(params, |row| self.decode_graft(row))
            .map_err(|e| self.sql(e))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| self.sql(e))??);
        }
        Ok(out)
    }

    /// The graft named `name` that is not pruned, if any.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn graft(&self, name: &GraftName) -> Result<Option<GraftRecord>> {
        Ok(self
            .query_grafts("WHERE name = ?1 AND state <> 'pruned'", [name.as_str()])?
            .pop())
    }

    /// The graft with `id`, in any state.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn graft_by_id(&self, id: GraftId) -> Result<Option<GraftRecord>> {
        Ok(self
            .query_grafts("WHERE graft_id = ?1", [id.to_string()])?
            .pop())
    }

    /// Every graft, pruned ones included, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn grafts(&self) -> Result<Vec<GraftRecord>> {
        self.query_grafts("", [])
    }

    /// Deletes a graft's record and its op log rows. Prune calls this last,
    /// once the graft's files and pin are gone. Succeeds if it is already
    /// gone.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn delete_graft(&mut self, id: GraftId) -> Result<()> {
        self.conn
            .execute("DELETE FROM grafts WHERE graft_id = ?1", [id.to_string()])
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// The most recent pruned record named `name`, if a prune was
    /// interrupted before the record was deleted.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn pruned_graft(&self, name: &GraftName) -> Result<Option<GraftRecord>> {
        Ok(self
            .query_grafts("WHERE name = ?1 AND state = 'pruned'", [name.as_str()])?
            .pop())
    }

    /// Records that layer `key` is in the cache. Idempotent.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn record_layer(&mut self, key: &LayerKey, path: &Path, build: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO layers (layer_key, path, build, built_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (layer_key) DO NOTHING",
                (
                    key.to_string(),
                    graft_core::path_to_bytes(path),
                    build,
                    Timestamp::now().as_millis(),
                ),
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// Records that graft `graft` uses layer `key`. Idempotent.
    ///
    /// # Errors
    ///
    /// SQLite errors, including a foreign-key error if either is unknown.
    pub fn add_layer_ref(&mut self, graft: GraftId, key: &LayerKey) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO layer_refs (graft_id, layer_key) VALUES (?1, ?2)
                 ON CONFLICT DO NOTHING",
                (graft.to_string(), key.to_string()),
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// How many grafts reference layer `key`.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn layer_ref_count(&self, key: &LayerKey) -> Result<u64> {
        self.conn
            .query_row(
                "SELECT count(*) FROM layer_refs WHERE layer_key = ?1",
                [key.to_string()],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| u64::try_from(n).unwrap_or(0))
            .map_err(|e| self.sql(e))
    }

    /// Every layer in the cache with its reference count, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn layers(&self) -> Result<Vec<LayerRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT l.layer_key, l.path, l.build, l.built_at, count(r.graft_id)
                 FROM layers l LEFT JOIN layer_refs r ON r.layer_key = l.layer_key
                 GROUP BY l.layer_key ORDER BY l.built_at, l.layer_key",
            )
            .map_err(|e| self.sql(e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| self.sql(e))?;
        let mut out = Vec::new();
        for row in rows {
            let (key, path, build, built_at, refs) = row.map_err(|e| self.sql(e))?;
            out.push(LayerRecord {
                key: key
                    .parse()
                    .map_err(|e| self.corrupt(format!("layers.layer_key: {e}")))?,
                path: graft_core::path_from_bytes(path),
                build,
                built_at: Timestamp::from_millis(built_at),
                refs: u64::try_from(refs).unwrap_or(0),
            });
        }
        Ok(out)
    }

    /// The layers graft `graft` uses.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`StoreError::Corrupt`].
    pub fn graft_layers(&self, graft: GraftId) -> Result<Vec<LayerKey>> {
        let mut stmt = self
            .conn
            .prepare("SELECT layer_key FROM layer_refs WHERE graft_id = ?1 ORDER BY layer_key")
            .map_err(|e| self.sql(e))?;
        let keys = stmt
            .query_map([graft.to_string()], |r| r.get::<_, String>(0))
            .map_err(|e| self.sql(e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| self.sql(e))?;
        keys.into_iter()
            .map(|k| {
                k.parse()
                    .map_err(|e| self.corrupt(format!("layer_refs.layer_key: {e}")))
            })
            .collect()
    }

    /// Forgets layer `key`. Refuses while any graft references it.
    ///
    /// # Errors
    ///
    /// [`StoreError::LayerInUse`] if it is referenced, plus SQLite errors.
    pub fn delete_layer(&mut self, key: &LayerKey) -> Result<()> {
        let refs = self.layer_ref_count(key)?;
        if refs > 0 {
            return Err(StoreError::LayerInUse { key: *key, refs });
        }
        self.conn
            .execute("DELETE FROM layers WHERE layer_key = ?1", [key.to_string()])
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// Whether the user approved the commands identified by `hash`.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn is_trusted(&self, hash: &CommandHash) -> Result<bool> {
        self.conn
            .query_row(
                "SELECT 1 FROM trusted_commands WHERE command_hash = ?1",
                [hash.to_string()],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
            .map_err(|e| self.sql(e))
    }

    /// Records the user's approval of the commands identified by `hash`;
    /// `description` says what they were, for later display. Idempotent.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn trust(&mut self, hash: &CommandHash, description: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO trusted_commands (command_hash, description, trusted_at)
                 VALUES (?1, ?2, ?3) ON CONFLICT (command_hash) DO NOTHING",
                (hash.to_string(), description, Timestamp::now().as_millis()),
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// Moves a graft to `next`, enforcing [`GraftState::can_become`].
    ///
    /// Moves graft `id` to a new base commit (`graft rebase`). The ref it
    /// was based on no longer names its base, so it is dropped.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn set_base(&mut self, id: GraftId, base: &CommitId) -> Result<()> {
        self.conn
            .execute(
                "UPDATE grafts SET base_commit = ?2, base_ref = NULL, updated_at = ?3
                 WHERE graft_id = ?1",
                (id.to_string(), base.as_str(), Timestamp::now().as_millis()),
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// Records the ref graft `id` was based on, as `graft new` was told to
    /// read it (ADR 0073).
    ///
    /// # Errors
    ///
    /// SQLite errors, including a ref longer than 255 bytes.
    pub fn set_base_ref(&mut self, id: GraftId, base_ref: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE grafts SET base_ref = ?2, updated_at = ?3 WHERE graft_id = ?1",
                (id.to_string(), base_ref, Timestamp::now().as_millis()),
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// # Errors
    ///
    /// [`StoreError::NoSuchGraft`], [`StoreError::InvalidTransition`], and
    /// [`StoreError::NameTaken`] when un-pruning is attempted.
    pub fn set_state(&mut self, id: GraftId, next: GraftState) -> Result<GraftRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|source| StoreError::Sqlite {
                path: self.path.clone(),
                source,
            })?;
        let path = self.path.clone();
        let sql = |source| StoreError::Sqlite {
            path: path.clone(),
            source,
        };
        let current: Option<(String, String)> = tx
            .query_row(
                "SELECT name, state FROM grafts WHERE graft_id = ?1",
                [id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(sql)?;
        let Some((name, state)) = current else {
            return Err(StoreError::NoSuchGraft { id });
        };
        let corrupt = |detail: String| StoreError::Corrupt {
            path: path.clone(),
            detail,
        };
        let name: GraftName = name
            .parse()
            .map_err(|e| corrupt(format!("grafts.name: {e}")))?;
        let from: GraftState = state
            .parse()
            .map_err(|e| corrupt(format!("grafts.state: {e}")))?;
        if !from.can_become(next) {
            return Err(StoreError::InvalidTransition {
                name,
                from,
                to: next,
            });
        }
        tx.execute(
            "UPDATE grafts SET state = ?1, updated_at = ?2 WHERE graft_id = ?3",
            (next.as_str(), Timestamp::now().as_millis(), id.to_string()),
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        self.graft_by_id(id)?.ok_or(StoreError::NoSuchGraft { id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_record(id_byte: u8) -> RootRecord {
        RootRecord {
            id: RootId::from_bytes([id_byte; 16]),
            path: PathBuf::from("/src/app"),
            first_commit: "a".repeat(40).parse().unwrap(),
            registered_at: Timestamp::from_millis(1_000),
        }
    }

    fn fresh() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let (store, reg) = Store::create(dir.path(), &root_record(1)).unwrap();
        assert_eq!(reg, Registration::Created);
        (dir, store)
    }

    fn name(s: &str) -> GraftName {
        s.parse().unwrap()
    }

    fn commit() -> CommitId {
        "b".repeat(40).parse().unwrap()
    }

    #[test]
    fn create_is_idempotent_and_returns_the_root() {
        let (dir, store) = fresh();
        assert_eq!(store.root().unwrap(), root_record(1));
        drop(store);
        let (again, reg) = Store::create(dir.path(), &root_record(1)).unwrap();
        assert_eq!(reg, Registration::Existing);
        assert_eq!(again.root().unwrap(), root_record(1));
    }

    #[test]
    fn create_refuses_a_different_root_in_the_same_directory() {
        let (dir, _store) = fresh();
        let err = Store::create(dir.path(), &root_record(2)).unwrap_err();
        assert!(matches!(err, StoreError::RootMismatch { .. }), "{err:?}");
    }

    #[test]
    fn a_ref_graft_round_trips_its_kind_reference_and_overlays() {
        let (_dir, mut store) = fresh();
        let overlays = vec![PathBuf::from("web/node_modules"), PathBuf::from("we ird/ü")];
        let g = store
            .create_ref_graft(
                &name("ref-1a2b3c4d5e6f"),
                &commit(),
                BackendKind::Fuse,
                "origin/main",
                &overlays,
            )
            .unwrap();
        assert_eq!(g.kind, GraftKind::Ref);
        assert!(g.is_ref());
        assert_eq!(g.reference.as_deref(), Some("origin/main"));
        assert_eq!(store.graft(&name("ref-1a2b3c4d5e6f")).unwrap(), Some(g));

        // An ordinary graft keeps the defaults.
        let plain = store
            .create_graft(&name("auth"), &commit(), BackendKind::Reflink)
            .unwrap();
        assert_eq!(plain.kind, GraftKind::Graft);
        assert!(!plain.is_ref());
        assert!(plain.reference.is_none());
        assert_eq!(plain.overlays, Vec::<PathBuf>::new());
    }

    #[test]
    fn open_requires_an_existing_database() {
        let dir = tempfile::tempdir().unwrap();
        let err = Store::open(dir.path()).unwrap_err();
        assert!(matches!(err, StoreError::Io { .. }), "{err:?}");
        assert!(!Store::db_path(dir.path()).exists(), "open must not create");
    }

    #[test]
    fn uses_wal_and_foreign_keys() {
        let (_dir, store) = fresh();
        let mode: String = store
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let fk: bool = store
            .conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert!(fk);
    }

    #[cfg(unix)]
    #[test]
    fn root_directory_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root_dir = dir.path().join("roots/abc");
        Store::create(&root_dir, &root_record(1)).unwrap();
        for d in [dir.path().join("roots"), root_dir] {
            let mode = std::fs::metadata(&d).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", d.display());
        }
    }

    #[test]
    fn graft_lifecycle() {
        let (_dir, mut store) = fresh();
        let g = store
            .create_graft(&name("auth"), &commit(), BackendKind::Reflink)
            .unwrap();
        assert_eq!(g.state, GraftState::Created);
        assert_eq!(store.graft(&name("auth")).unwrap(), Some(g.clone()));
        assert_eq!(store.graft_by_id(g.id).unwrap(), Some(g.clone()));

        let live = store.set_state(g.id, GraftState::Live).unwrap();
        assert_eq!(live.state, GraftState::Live);
        assert!(live.updated_at >= g.updated_at);
        assert_eq!(live.created_at, g.created_at);

        let err = store.set_state(g.id, GraftState::Live).unwrap_err();
        assert!(
            matches!(err, StoreError::InvalidTransition { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn names_are_unique_among_unpruned_grafts() {
        let (_dir, mut store) = fresh();
        let first = store
            .create_graft(&name("auth"), &commit(), BackendKind::Reflink)
            .unwrap();
        let err = store
            .create_graft(&name("auth"), &commit(), BackendKind::Reflink)
            .unwrap_err();
        assert!(matches!(err, StoreError::NameTaken { .. }), "{err:?}");
        assert_eq!(err.to_string(), "a graft named auth already exists");

        // Once pruned, the name is free again; the pruned record remains.
        store.set_state(first.id, GraftState::Pruned).unwrap();
        assert_eq!(store.graft(&name("auth")).unwrap(), None);
        let second = store
            .create_graft(&name("auth"), &commit(), BackendKind::Reflink)
            .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(store.grafts().unwrap().len(), 2);

        let err = store.set_state(first.id, GraftState::Live).unwrap_err();
        assert!(
            matches!(err, StoreError::InvalidTransition { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn delete_graft_removes_the_row_and_its_op_log() {
        let (_dir, mut store) = fresh();
        let g = store
            .create_graft(&name("gone"), &commit(), BackendKind::Reflink)
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO op_log (graft_id, seq, at, kind, path) VALUES (?1, 1, 0, 'write', x'61')",
                [g.id.to_string()],
            )
            .unwrap();
        store.delete_graft(g.id).unwrap();
        store.delete_graft(g.id).unwrap();
        assert_eq!(store.graft_by_id(g.id).unwrap(), None);
        let ops: i64 = store
            .conn
            .query_row("SELECT count(*) FROM op_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ops, 0, "op log rows must cascade");
    }

    #[test]
    fn finds_an_interrupted_prune() {
        let (_dir, mut store) = fresh();
        let g = store
            .create_graft(&name("half"), &commit(), BackendKind::Reflink)
            .unwrap();
        assert_eq!(store.pruned_graft(&name("half")).unwrap(), None);
        store.set_state(g.id, GraftState::Pruned).unwrap();
        assert_eq!(store.pruned_graft(&name("half")).unwrap().unwrap().id, g.id);
    }

    #[test]
    fn set_state_on_a_missing_graft() {
        let (_dir, mut store) = fresh();
        let id = GraftId::from_bytes([9; 16]);
        let err = store.set_state(id, GraftState::Live).unwrap_err();
        assert!(matches!(err, StoreError::NoSuchGraft { .. }), "{err:?}");
    }

    #[test]
    fn grafts_are_listed_oldest_first() {
        let (_dir, mut store) = fresh();
        for n in ["c", "a", "b"] {
            store
                .create_graft(&name(n), &commit(), BackendKind::Reflink)
                .unwrap();
        }
        let grafts = store.grafts().unwrap();
        let mut expected = grafts.clone();
        expected.sort_by(|a, b| (a.created_at, &a.name).cmp(&(b.created_at, &b.name)));
        assert_eq!(grafts, expected);
        assert_eq!(grafts.len(), 3);
    }

    #[test]
    fn an_adopted_graft_is_live_in_its_own_directory() {
        let (_dir, mut store) = fresh();
        let dir = PathBuf::from("/home/agent/scratch/api");
        let record = store.adopt_graft(&name("api"), &commit(), &dir).unwrap();
        assert_eq!(record.state, GraftState::Live);
        assert_eq!(record.workdir.as_deref(), Some(dir.as_path()));
        assert_eq!(store.graft(&name("api")).unwrap().unwrap(), record);
        assert_eq!(
            store
                .adopted()
                .unwrap()
                .iter()
                .map(|g| &g.name)
                .collect::<Vec<_>>(),
            vec![&name("api")]
        );
        // A graft graft created has no directory of its own.
        let created = store
            .create_graft(&name("own"), &commit(), BackendKind::Reflink)
            .unwrap();
        assert_eq!(created.workdir, None);
        assert_eq!(store.adopted().unwrap().len(), 1);
        // The name is taken while it is not pruned.
        let err = store
            .adopt_graft(&name("api"), &commit(), &dir)
            .unwrap_err();
        assert!(matches!(err, StoreError::NameTaken { .. }), "{err:?}");
    }

    #[test]
    fn database_constraints_back_up_the_types() {
        let (_dir, store) = fresh();
        let bad_state = store.conn.execute(
            "INSERT INTO grafts VALUES (?1, 'x', ?2, 'deleted', 0, 0)",
            ("0".repeat(32), "b".repeat(40)),
        );
        assert!(bad_state.is_err());
        let second_root = store.conn.execute(
            "INSERT INTO roots VALUES (2, ?1, x'00', ?2, 0)",
            ("0".repeat(32), "b".repeat(40)),
        );
        assert!(second_root.is_err());
    }

    #[test]
    fn layer_refs_follow_grafts() {
        let (_dir, mut store) = fresh();
        let key = LayerKey::from_bytes([4; 32]);
        store
            .record_layer(&key, Path::new("node_modules"), "npm ci")
            .unwrap();
        store
            .record_layer(&key, Path::new("node_modules"), "npm ci")
            .unwrap();
        let a = store
            .create_graft(&name("a"), &commit(), BackendKind::Reflink)
            .unwrap();
        let b = store
            .create_graft(&name("b"), &commit(), BackendKind::Reflink)
            .unwrap();
        store.add_layer_ref(a.id, &key).unwrap();
        store.add_layer_ref(a.id, &key).unwrap();
        store.add_layer_ref(b.id, &key).unwrap();
        assert_eq!(store.layer_ref_count(&key).unwrap(), 2);
        assert_eq!(store.graft_layers(a.id).unwrap(), [key]);
        let layers = store.layers().unwrap();
        assert_eq!((layers.len(), layers[0].refs), (1, 2));
        assert_eq!(layers[0].path, Path::new("node_modules"));

        let err = store.delete_layer(&key).unwrap_err();
        assert!(
            matches!(err, StoreError::LayerInUse { refs: 2, .. }),
            "{err:?}"
        );
        // Deleting a graft (prune's last step) releases its references.
        store.delete_graft(a.id).unwrap();
        store.delete_graft(b.id).unwrap();
        assert_eq!(store.layer_ref_count(&key).unwrap(), 0);
        store.delete_layer(&key).unwrap();
        assert_eq!(store.layers().unwrap().len(), 0);
    }

    #[test]
    fn the_database_refuses_to_orphan_references() {
        let (_dir, mut store) = fresh();
        let key = LayerKey::from_bytes([5; 32]);
        store.record_layer(&key, Path::new("x"), "b").unwrap();
        let g = store
            .create_graft(&name("g"), &commit(), BackendKind::Reflink)
            .unwrap();
        store.add_layer_ref(g.id, &key).unwrap();
        // Bypassing delete_layer's check still cannot drop a referenced layer.
        let raw = store.conn.execute("DELETE FROM layers", []);
        assert!(raw.is_err(), "foreign key must protect referenced layers");
        // Nor can a reference point at an unknown layer.
        let missing = LayerKey::from_bytes([6; 32]);
        assert!(store.add_layer_ref(g.id, &missing).is_err());
    }

    #[test]
    fn trust_is_recorded_per_hash() {
        let (_dir, mut store) = fresh();
        let h = CommandHash::from_bytes([7; 32]);
        assert!(!store.is_trusted(&h).unwrap());
        store.trust(&h, "node_modules: npm ci").unwrap();
        store.trust(&h, "node_modules: npm ci").unwrap();
        assert!(store.is_trusted(&h).unwrap());
        assert!(!store.is_trusted(&CommandHash::from_bytes([8; 32])).unwrap());
    }

    #[test]
    fn integrity_check_passes() {
        let (_dir, store) = fresh();
        assert_eq!(store.integrity_check().unwrap(), Vec::<String>::new());
    }
}
