//! What a Root's database says about itself, read without opening it.
//!
//! `graft doctor` has to describe every Root under `$GRAFT_HOME`, including
//! ones this build cannot open, and it must not migrate anything to find
//! out. [`inspect_roots`] therefore reads each database through a read-only
//! connection: `PRAGMA user_version`, the `roots` row when there is one, and
//! the [`crate::writer`] record next to the file. Nothing here takes
//! the write lock, so a Root whose graft is running is inspected as it is
//! (ADR 0079).

use std::path::{Path, PathBuf};

use graft_core::{GraftHome, RootId, path_from_bytes};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::writer::{self, Writer};
use crate::{BUSY_TIMEOUT, Result, SCHEMA_VERSION, Store, StoreError};

/// How a database's schema version compares with this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The same schema this build writes.
    Current,
    /// An older schema: the next command that opens the Root migrates it.
    Older,
    /// A newer schema: this build cannot open the Root at all.
    Newer,
}

/// One Root's database, as it is on disk.
#[derive(Debug, Clone)]
pub struct RootSchema {
    /// The Root's directory, `$GRAFT_HOME/roots/<root-id>`.
    pub dir: PathBuf,
    /// The ID from the directory name, when it names a Root.
    pub id: Option<RootId>,
    /// The working tree the database records, when the database can be read.
    pub path: Option<PathBuf>,
    /// The schema version found; `None` if the database could not be read.
    pub found: Option<u32>,
    /// The graft that last opened the Root, if one is recorded.
    pub writer: Option<Writer>,
    /// Why the database could not be read, when it could not.
    pub error: Option<String>,
}

impl RootSchema {
    /// The database file.
    #[must_use]
    pub fn database(&self) -> PathBuf {
        Store::db_path(&self.dir)
    }

    /// How [`RootSchema::found`] compares with [`SCHEMA_VERSION`].
    #[must_use]
    pub fn standing(&self) -> Option<Standing> {
        let found = self.found?;
        Some(match found.cmp(&SCHEMA_VERSION) {
            std::cmp::Ordering::Equal => Standing::Current,
            std::cmp::Ordering::Less => Standing::Older,
            std::cmp::Ordering::Greater => Standing::Newer,
        })
    }

    /// The version the database was last opened by, as text for a report.
    #[must_use]
    pub fn written_by(&self) -> Option<&str> {
        self.writer.as_ref().map(|w| w.version.as_str())
    }
}

/// Every Root under `home`, sorted by working-tree path, read without
/// migrating any of them. A database that cannot be read is reported with
/// its error rather than skipped, so a Root written by a newer graft stays
/// visible.
///
/// # Errors
///
/// Only if `$GRAFT_HOME/roots` exists but cannot be listed.
pub fn inspect_roots(home: &GraftHome) -> Result<Vec<RootSchema>> {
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
        let id = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<RootId>().ok());
        let root_dir = entry.path();
        if !Store::db_path(&root_dir).is_file() {
            continue;
        }
        roots.push(inspect_one(root_dir, id));
    }
    roots.sort_by(|a, b| {
        a.path
            .as_ref()
            .unwrap_or(&a.dir)
            .cmp(b.path.as_ref().unwrap_or(&b.dir))
            .then_with(|| a.dir.cmp(&b.dir))
    });
    Ok(roots)
}

/// One Root's directory, as it is on disk.
#[must_use]
pub fn inspect(root_dir: &Path) -> RootSchema {
    let id = root_dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.parse::<RootId>().ok());
    inspect_one(root_dir.to_owned(), id)
}

fn inspect_one(dir: PathBuf, id: Option<RootId>) -> RootSchema {
    let mut out = RootSchema {
        writer: writer::read(&dir),
        dir,
        id,
        path: None,
        found: None,
        error: None,
    };
    match read_database(&Store::db_path(&out.dir)) {
        Ok((found, path)) => {
            out.found = Some(found);
            out.path = path;
        }
        Err(e) => out.error = Some(e),
    }
    out
}

/// The schema version and recorded working tree, read-only.
fn read_database(db: &Path) -> std::result::Result<(u32, Option<PathBuf>), String> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    conn.busy_timeout(BUSY_TIMEOUT).map_err(|e| e.to_string())?;
    let found: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|e| e.to_string())?;
    // A newer schema may have changed the table; the path is worth trying for
    // a message that names the Root, but never worth failing over.
    let path = conn
        .query_row("SELECT path FROM roots WHERE singleton = 1", [], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .optional()
        .ok()
        .flatten()
        .map(path_from_bytes);
    Ok((found, path))
}

/// One graft, as its Root's database has it, read without opening the Root.
#[derive(Debug, Clone)]
pub struct GraftSummary {
    /// The graft's name.
    pub name: String,
    /// Its recorded state (`created`, `live`, `integrated`).
    pub state: String,
    /// The backend that materialises it, when the schema records one.
    pub backend: Option<String>,
    /// When its record last changed, in milliseconds since the Unix epoch.
    pub updated_at: Option<i64>,
}

/// The grafts (not ref grafts, not pruned ones) a Root's database records,
/// read through a read-only connection so `graft doctor` can account for
/// their disk without migrating the Root (ADR 0079).
///
/// # Errors
///
/// The database's error as text; a Root this build cannot read is reported
/// by [`inspect_roots`] as well, so the caller decides what to say.
pub fn inspect_grafts(root_dir: &Path) -> std::result::Result<Vec<GraftSummary>, String> {
    let conn =
        Connection::open_with_flags(Store::db_path(root_dir), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
    conn.busy_timeout(BUSY_TIMEOUT).map_err(|e| e.to_string())?;
    // `backend` and `kind` arrived in later schemas; an older Root is still
    // worth accounting for, without them.
    let full = "SELECT name, state, backend, updated_at FROM grafts \
                WHERE state <> 'pruned' AND kind <> 'ref' ORDER BY name";
    let rows = conn
        .prepare(full)
        .and_then(|mut stmt| {
            let rows = stmt
                .query_map([], |r| {
                    Ok(GraftSummary {
                        name: r.get(0)?,
                        state: r.get(1)?,
                        backend: r.get(2)?,
                        updated_at: r.get(3)?,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .or_else(|_| {
            let mut stmt = conn.prepare(
                "SELECT name, state, NULL, updated_at FROM grafts WHERE state <> 'pruned' \
                 ORDER BY name",
            )?;
            stmt.query_map([], |r| {
                Ok(GraftSummary {
                    name: r.get(0)?,
                    state: r.get(1)?,
                    backend: None,
                    updated_at: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()
        })
        .map_err(|e| e.to_string())?;
    Ok(rows)
}
