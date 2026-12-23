//! What a Root says about the graft that wrote it, and what a build says
//! about a Root it cannot read (ADR 0079).
//!
//! Fixture helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use graft_core::{RootId, Timestamp};
use graft_store::{RootRecord, SCHEMA_VERSION, Standing, Store, StoreError};
use rusqlite::Connection;

const MIGRATIONS: [&str; 14] = [
    include_str!("../src/schema/v1.sql"),
    include_str!("../src/schema/v2.sql"),
    include_str!("../src/schema/v3.sql"),
    include_str!("../src/schema/v4.sql"),
    include_str!("../src/schema/v5.sql"),
    include_str!("../src/schema/v6.sql"),
    include_str!("../src/schema/v7.sql"),
    include_str!("../src/schema/v8.sql"),
    include_str!("../src/schema/v9.sql"),
    include_str!("../src/schema/v10.sql"),
    include_str!("../src/schema/v11.sql"),
    include_str!("../src/schema/v12.sql"),
    include_str!("../src/schema/v13.sql"),
    include_str!("../src/schema/v14.sql"),
];

fn record() -> RootRecord {
    RootRecord {
        id: RootId::from_bytes([7; 16]),
        path: std::path::PathBuf::from("/src/app"),
        first_commit: "c".repeat(40).parse().unwrap(),
        registered_at: Timestamp::from_millis(42),
    }
}

/// Leaves the database in `dir` as a graft at `version` would have.
fn database_at(dir: &Path, version: u32) {
    assert_eq!(
        u32::try_from(MIGRATIONS.len()).unwrap(),
        SCHEMA_VERSION,
        "add every new migration here"
    );
    std::fs::create_dir_all(dir).unwrap();
    let db = Store::db_path(dir);
    let conn = Connection::open(&db).unwrap();
    for sql in &MIGRATIONS[..version as usize] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", version).unwrap();
    let record = record();
    conn.execute(
        "INSERT INTO roots VALUES (1, ?1, ?2, ?3, ?4)",
        (
            record.id.to_string(),
            graft_core::path_to_bytes(&record.path),
            record.first_commit.as_str(),
            record.registered_at.as_millis(),
        ),
    )
    .unwrap();
}

fn user_version(dir: &Path) -> u32 {
    let conn = Connection::open(Store::db_path(dir)).unwrap();
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// Writes the record a graft leaves next to the database.
fn written_by(dir: &Path, version: &str, schema: u32) {
    std::fs::write(
        graft_store::writer::path(dir),
        format!("version={version}\nschema={schema}\nopened=2026-12-15T09:00:00.000Z\n"),
    )
    .unwrap();
}

#[test]
fn opening_a_root_records_which_graft_opened_it() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Store::create(dir.path(), &record()).unwrap();
    assert_eq!(store.schema_upgraded(), None, "nothing to migrate");
    let writer = graft_store::writer::read(dir.path()).unwrap();
    assert_eq!(writer.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(writer.schema, SCHEMA_VERSION);
    assert!(writer.opened.is_some());
}

#[test]
fn opening_an_older_root_reports_the_migration_it_made() {
    let dir = tempfile::tempdir().unwrap();
    database_at(dir.path(), 10);
    written_by(dir.path(), "0.2.1", 10);

    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.schema_upgraded(), Some((10, Some("0.2.1"))));
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    // The record now names this graft: it is the one that moved the Root.
    let writer = graft_store::writer::read(dir.path()).unwrap();
    assert_eq!(writer.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(writer.schema, SCHEMA_VERSION);
}

#[test]
fn opening_a_root_at_the_current_schema_reports_no_migration() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Store::create(dir.path(), &record()).unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert_eq!(store.schema_upgraded(), None);
}

#[test]
fn opening_a_newer_root_names_the_graft_that_wrote_it() {
    let dir = tempfile::tempdir().unwrap();
    database_at(dir.path(), SCHEMA_VERSION);
    let conn = Connection::open(Store::db_path(dir.path())).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);
    written_by(dir.path(), "0.4.0", SCHEMA_VERSION + 1);

    let err = Store::open(dir.path()).unwrap_err();
    assert!(
        matches!(
            err,
            StoreError::SchemaTooNew {
                found,
                supported,
                ..
            } if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
        ),
        "{err}"
    );
    let text = err.to_string();
    assert!(text.contains("written by graft 0.4.0"), "{text}");
    assert!(text.contains("upgrade graft"), "{text}");
    // Nothing was changed to find that out.
    assert_eq!(user_version(dir.path()), SCHEMA_VERSION + 1);
}

#[test]
fn inspection_reads_a_version_without_migrating_anything() {
    let dir = tempfile::tempdir().unwrap();
    database_at(dir.path(), 10);
    written_by(dir.path(), "0.2.1", 10);

    let root = graft_store::inspect(dir.path());
    assert_eq!(root.found, Some(10));
    assert_eq!(root.standing(), Some(Standing::Older));
    assert_eq!(root.written_by(), Some("0.2.1"));
    assert_eq!(root.path.as_deref(), Some(Path::new("/src/app")));
    assert_eq!(root.error, None);
    assert_eq!(user_version(dir.path()), 10, "inspection must not migrate");
}

#[test]
fn inspection_reports_a_newer_root_and_its_working_tree() {
    let dir = tempfile::tempdir().unwrap();
    database_at(dir.path(), SCHEMA_VERSION);
    let conn = Connection::open(Store::db_path(dir.path())).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);

    let root = graft_store::inspect(dir.path());
    assert_eq!(root.standing(), Some(Standing::Newer));
    assert_eq!(root.writer, None);
    // The path is still read, so doctor can say which Root it is.
    assert_eq!(root.path.as_deref(), Some(Path::new("/src/app")));
}

#[test]
fn inspection_of_something_that_is_not_a_database_says_why() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(Store::db_path(dir.path()), "not a database").unwrap();
    let root = graft_store::inspect(dir.path());
    assert_eq!(root.found, None);
    assert_eq!(root.standing(), None);
    assert!(root.error.is_some(), "{root:?}");
}

#[test]
fn inspection_lists_every_root_including_the_ones_it_cannot_open() {
    let home = tempfile::tempdir().unwrap();
    let home = graft_core::GraftHome::from_path(home.path()).unwrap();
    let (store, _) = Store::create(&home.root_dir(&record().id), &record()).unwrap();
    drop(store);

    let newer = RootId::from_bytes([9; 16]);
    database_at(&home.root_dir(&newer), 11);
    let conn = Connection::open(Store::db_path(&home.root_dir(&newer))).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);

    let roots = graft_store::inspect_roots(&home).unwrap();
    assert_eq!(roots.len(), 2);
    assert_eq!(roots[0].standing(), Some(Standing::Current));
    assert_eq!(roots[1].standing(), Some(Standing::Newer));
}
