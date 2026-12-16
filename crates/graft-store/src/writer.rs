//! Which graft last opened a Root: `$GRAFT_HOME/roots/<root-id>/written-by`.
//!
//! `PRAGMA user_version` says how a Root's database must be read, not which
//! graft wrote it, and after a one-way migration the version alone leaves a
//! person guessing whether the binary in front of them is the one that moved
//! the Root forward. Graft records that in a sidecar next to the database
//! rather than inside it, so recording it can never make a Root unreadable
//! to an older graft (ADR 0073).
//!
//! The file is UTF-8 text, one `key=value` per line, mode 0600:
//!
//! ```text
//! version=0.3.0
//! schema=11
//! opened=2026-12-16T10:30:00.000Z
//! ```
//!
//! Unknown keys are ignored, a missing or malformed file means "not
//! recorded", and failing to write it never fails the command: it is a
//! diagnostic, not state the database depends on.

use std::path::{Path, PathBuf};

use graft_core::Timestamp;

use crate::SCHEMA_VERSION;

/// File name of the record inside a Root's directory.
pub const FILE_NAME: &str = "written-by";

/// The graft that last opened a Root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writer {
    /// Its version, e.g. `0.3.0`.
    pub version: String,
    /// The schema version it left the database at.
    pub schema: u32,
    /// When it last opened the Root (RFC 3339), when recorded.
    pub opened: Option<String>,
}

/// Path of the record for the Root in `root_dir`.
#[must_use]
pub fn path(root_dir: &Path) -> PathBuf {
    root_dir.join(FILE_NAME)
}

/// The last graft recorded as having opened the Root in `root_dir`.
#[must_use]
pub fn read(root_dir: &Path) -> Option<Writer> {
    let text = std::fs::read_to_string(path(root_dir)).ok()?;
    let mut version = None;
    let mut schema = None;
    let mut opened = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "version" => version = Some(value.trim().to_owned()),
            "schema" => schema = value.trim().parse().ok(),
            "opened" => opened = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    Some(Writer {
        version: version?,
        schema: schema?,
        opened,
    })
}

/// Records this graft as the last one to open the Root in `root_dir`, unless
/// that is already what the file says. Best effort: a Root on a filesystem
/// that has gone read-only still works, it just cannot say who wrote it.
pub(crate) fn record(root_dir: &Path) {
    let version = env!("CARGO_PKG_VERSION");
    if read(root_dir).is_some_and(|w| w.version == version && w.schema == SCHEMA_VERSION) {
        return;
    }
    let body = format!(
        "version={version}\nschema={SCHEMA_VERSION}\nopened={}\n",
        Timestamp::now()
    );
    // Written aside and renamed, so a concurrent reader sees a whole file.
    let tmp = root_dir.join(format!("{FILE_NAME}.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, body.as_bytes()).is_ok()
        && std::fs::rename(&tmp, path(root_dir)).is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path());
        let writer = read(dir.path()).unwrap();
        assert_eq!(writer.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(writer.schema, SCHEMA_VERSION);
        assert!(writer.opened.is_some());
    }

    #[test]
    fn reading_a_missing_or_odd_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        std::fs::write(path(dir.path()), "nonsense\n").unwrap();
        assert_eq!(read(dir.path()), None);
        // Unknown keys are ignored; a full record is still read.
        std::fs::write(path(dir.path()), "future=1\nversion=0.2.1\nschema=9\n").unwrap();
        let writer = read(dir.path()).unwrap();
        assert_eq!((writer.version.as_str(), writer.schema), ("0.2.1", 9));
        assert_eq!(writer.opened, None);
    }
}
