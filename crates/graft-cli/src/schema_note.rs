//! One line on stderr when a command migrates a Root's schema forward.
//!
//! Opening a Root written by an older graft applies every pending migration,
//! and migrations are one-way: the older graft can no longer open that Root
//! afterwards. On a machine where several agents share one Root, the command
//! that moved it should say so rather than leave the next agent to hit a
//! refusal with no explanation (ADR 0073). `graft doctor` always reports it.
//!
//! Said once per process, on stderr, so scripts that read stdout are
//! unaffected.

use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use graft_store::Store;

/// Whether this process has already said so.
static SAID: AtomicBool = AtomicBool::new(false);

/// Notes the migration `store`'s open performed, if it performed one.
pub(crate) fn migrated(store: &Store) {
    let Some((from, written_by)) = store.schema_upgraded() else {
        return;
    };
    if SAID.swap(true, Ordering::Relaxed) {
        return;
    }
    let older = if written_by == Some(env!("CARGO_PKG_VERSION")) {
        "older graft binaries".to_owned()
    } else {
        written_by.map_or_else(
            || "older graft binaries".to_owned(),
            |version| format!("graft {version} (which wrote it)"),
        )
    };
    let _ = writeln!(
        std::io::stderr(),
        "graft: warning: upgraded the Root at {} from schema v{from} to v{}; migrations are \
         one-way, so {older} can no longer open it (`graft doctor` shows every Root's schema)",
        store.path().display(),
        graft_store::SCHEMA_VERSION,
    );
}
