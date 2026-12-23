//! Filesystem backends for grafts.
//!
//! [`FsBackend`] is how grafts are materialised. [`ReflinkBackend`] gives
//! each graft a real working tree whose unchanged files are reflinks of
//! Root's (ADR 0003). `VirtualBackend` serves grafts lazily from
//! Root's object store, with writes going to a private delta, through
//! [`view::GraftView`], the platform-independent tree model: over FUSE on
//! Linux (ADRs 0006, 0008) and NFS loopback on macOS (ADR 0009).
//! [`unshared_bytes`] measures what a graft really costs on disk.
//!
//! It also provides the host probing that `graft doctor` reports:
//!
//! - [`filesystem_type`]: which filesystem a path lives on.
//! - [`probe_reflink`]: whether that filesystem can clone files by reference
//!   (`FICLONE` on Linux, `clonefile(2)` on macOS), tested by actually
//!   cloning a scratch file rather than trusting the filesystem name.
//! - [`same_filesystem`]: reflinks only work within one filesystem.
//! - [`fuse_availability`] and [`nfs_client_availability`]: whether the
//!   virtual backends could run on this host.
//!
//! `graft-fs` is one of two crates allowed to contain `unsafe` (see
//! AGENTS.md §6). It is denied at the crate root and allowed only in the
//! private `sys` module, where every block carries a `SAFETY` comment.

#![deny(unsafe_code)]

use std::io;
use std::sync::OnceLock;

/// Whether a virtual graft may serve an unchanged file from Root's working
/// tree instead of from Root's object store (ADR 0059). On unless
/// `GRAFT_FS_BACKING=off`, which serves every file from the object store.
#[must_use]
pub fn backing_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !std::env::var_os("GRAFT_FS_BACKING").is_some_and(|v| {
            matches!(
                v.to_string_lossy().to_lowercase().as_str(),
                "off" | "0" | "false" | "no"
            )
        })
    })
}

mod backend;
mod capabilities;
mod changes;
mod clone;
mod fstype;
#[cfg(target_os = "linux")]
mod fuse;
mod lower;
#[cfg(any(target_os = "macos", test))]
mod nfs;
// Used by the NFS adapter, which is served on macOS only; compiled
// everywhere so that the handle table's rules are tested on every platform.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod nfs_handles;
mod reflink;
pub mod stats;
#[allow(unsafe_code)] // FFI to statfs, clonefile and ioctl; see each SAFETY comment.
mod sys;
mod usage;
pub mod view;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod virtual_backend;
mod write;

pub use backend::{
    CopyOutlook, CreateReport, FsBackend, FsError, GraftSpec, ReflinkBackend, Result,
};
pub use capabilities::{Availability, fuse_availability, nfs_client_availability};
pub use changes::{
    ChangesError, RebasedFile, layer_mounts, rebase_ops, replayed_delta, virtual_changes,
    virtual_diffs, virtual_disk_usage, without_ignored,
};
pub use clone::{CloneReport, CopyNotice, CopyNotifier, ReflinkCloner, clone_tree};
pub use fstype::{FsType, available_bytes, filesystem_type, same_filesystem};
pub use reflink::{REFLINK_MECHANISM, probe_reflink};

/// Makes every write the client has made to a graft's mount visible to
/// graftd, before its delta is read (ADR 0068).
///
/// The FUSE client hands a write to graftd as it is made, and graftd
/// journals an open file when a reader asks it to sync, so there is nothing
/// to flush. The macOS NFS client keeps dirty pages of its own, and graftd
/// cannot journal a write it has never been sent: a change set read without
/// them is missing that file. `sync(2)` is the only barrier macOS offers,
/// and it is machine-wide, so it is called only where a whole change set is
/// decided — a landing and a prune's safety check — and never on a plain
/// `graft status`.
///
/// # Errors
///
/// Never today; the signature leaves room for a per-backend flush that can
/// fail (a future `FSKit` or `ProjFS` backend).
pub fn settle_client_writes(kind: graft_core::BackendKind) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    if matches!(kind, graft_core::BackendKind::Nfs) {
        sys::sync_filesystems();
    }
    let _ = kind;
    Ok(())
}
pub use usage::{TreeUsage, human_bytes, tree_usage, unshared_bytes};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use virtual_backend::{Unmounted, VirtualBackend};
/// The virtual backend on Linux: grafts served over FUSE (ADR 0006).
#[cfg(target_os = "linux")]
pub type FuseBackend = VirtualBackend;
/// The virtual backend on macOS: grafts served over NFS loopback (ADR 0009).
#[cfg(target_os = "macos")]
pub type NfsBackend = VirtualBackend;
pub use view::Admission;
pub use write::{OpenMode, SetAttr};
