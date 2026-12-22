//! The one line `graft init` says about how this filesystem will make grafts
//! cost disk, so the bill is known before anyone spawns an agent rather than
//! after `graft new` prints how many files it copied.
//!
//! `graft doctor` reports the same facts per machine; init reports the ones
//! that decide what a graft of *this* repository costs, and says what they
//! mean. Nothing here changes behaviour: it measures and it says (ADR 0088).

use std::path::Path;

use graft_core::{BackendKind, CommitId, GraftHome};
use graft_fs::{FsType, human_bytes, probe_reflink, same_filesystem};
use graft_root::Repo;
use graft_root::tree::CheckoutSize;

use crate::Environment;

/// What a graft of this repository will cost on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cost {
    /// Unchanged files share blocks with Root (reflinks).
    Reflink,
    /// Every file is copied: a graft costs its full size.
    Copy,
    /// Files are served on demand: a graft materialises nothing.
    Virtual,
    /// Reflinks are supported, but grafts and Root sit on different
    /// filesystems, so the copy cannot happen.
    CopyAcrossFilesystems,
    /// The probe did not say.
    Unknown,
}

/// The filesystem facts behind the line, and the line itself.
#[derive(Debug, Clone)]
pub(crate) struct Capability {
    /// The repository's filesystem type, when it is known.
    filesystem: Option<FsType>,
    /// Whether reflinks work where grafts are made.
    reflink: Result<bool, String>,
    /// Whether the repository and `$GRAFT_HOME` are on one filesystem.
    same_filesystem: Option<bool>,
    /// The backend a new graft here gets.
    backend: BackendKind,
    /// Whether the machine can run that backend.
    backend_available: bool,
    /// The size of a checkout of Root's HEAD, when it could be read.
    checkout: Option<CheckoutSize>,
}

impl Capability {
    /// What a graft here will cost.
    pub(crate) fn cost(&self) -> Cost {
        if self.backend.is_virtual() {
            return if self.backend_available {
                Cost::Virtual
            } else {
                Cost::Unknown
            };
        }
        match self.reflink {
            Ok(true) if self.same_filesystem != Some(false) => Cost::Reflink,
            Ok(true) => Cost::CopyAcrossFilesystems,
            Ok(false) => Cost::Copy,
            Err(_) => Cost::Unknown,
        }
    }

    /// The line `graft init` prints for it.
    pub(crate) fn line(&self) -> String {
        let fs = self.filesystem.as_ref().map_or_else(
            || "This filesystem".to_owned(),
            |f| format!("Filesystem {}", f.name()),
        );
        let checkout = self.checkout.map_or_else(String::new, |c| {
            format!(" ({} files, {})", c.files, human_bytes(c.bytes))
        });
        let alternative: &str = if self.backend.is_virtual() || !virtual_available() {
            ""
        } else {
            " Grafts mounted over FUSE (GRAFT_FS=fuse) skip the copy and pay a slower read instead."
        };
        match self.cost() {
            Cost::Reflink => format!(
                "{fs} supports reflinks: each graft shares Root's unchanged files and costs only what it changes."
            ),
            Cost::Copy => format!(
                "{fs} cannot reflink: every graft copies Root's working tree and costs its full size on disk{checkout}, so ten grafts cost ten times that.{alternative}"
            ),
            Cost::CopyAcrossFilesystems => format!(
                "{fs} supports reflinks, but $GRAFT_HOME is on another filesystem, and reflinks cannot cross one: every graft copies Root's working tree and costs its full size on disk{checkout}."
            ),
            Cost::Virtual => format!(
                "Grafts here are virtual (backend {}): each one materialises nothing and stores only what it changes.",
                self.backend
            ),
            Cost::Unknown => match &self.reflink {
                Err(e) => format!(
                    "{fs}: cannot tell whether it reflinks (the probe failed: {e}); if it cannot, every graft costs its full size on disk{checkout}."
                ),
                Ok(_) => format!(
                    "Grafts here use the {} backend, which is unavailable on this machine; creating one will refuse until it is fixed (`graft doctor` says why).",
                    self.backend
                ),
            },
        }
    }

    /// The facts, as `graft init --json` carries them.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "type": self.filesystem.as_ref().map(FsType::name),
            "reflink": self.reflink.as_ref().ok().copied(),
            "same_filesystem": self.same_filesystem,
            "backend": self.backend.to_string(),
            "cost": match self.cost() {
                Cost::Reflink => "reflink",
                Cost::Copy => "full copy",
                Cost::CopyAcrossFilesystems => "full copy, across filesystems",
                Cost::Virtual => "virtual",
                Cost::Unknown => "unknown",
            },
            "checkout_files": self.checkout.map(|c| c.files),
            "checkout_bytes": self.checkout.map(|c| c.bytes),
        })
    }
}

/// Whether this platform can mount virtual grafts, with nothing assumed
/// about the repository.
fn virtual_available() -> bool {
    match BackendKind::platform_virtual() {
        Some(BackendKind::Fuse) => graft_fs::fuse_availability().is_available(),
        Some(BackendKind::Nfs) => graft_fs::nfs_client_availability().is_available(),
        _ => false,
    }
}

/// Measures `repo` and the Root directory `root_dir` grafts live in.
pub(crate) fn detect(env: &Environment, repo: &Repo, root_dir: &Path) -> Capability {
    let filesystem = graft_fs::filesystem_type(repo.workdir()).ok();
    let reflink = probe_reflink(root_dir).map_err(|e| e.to_string());
    let same = same_filesystem(repo.workdir(), root_dir).ok();
    let backend = crate::grafts::default_backend(env);
    let backend_available = match backend {
        BackendKind::Fuse => graft_fs::fuse_availability().is_available(),
        BackendKind::Nfs => graft_fs::nfs_client_availability().is_available(),
        BackendKind::Reflink => true,
    };
    let checkout = repo
        .head_commit()
        .and_then(|head: CommitId| repo.checkout_size(&head))
        .ok();
    Capability {
        filesystem,
        reflink,
        same_filesystem: same,
        backend,
        backend_available,
        checkout,
    }
}

/// The capability of the Root whose directory is `root_dir`, for
/// `graft init`.
pub(crate) fn of(
    env: &Environment,
    repo: &Repo,
    home: &GraftHome,
    root_id: &graft_core::RootId,
) -> Capability {
    detect(env, repo, &home.root_dir(root_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(cost: Cost) -> Capability {
        let (reflink, same, backend) = match cost {
            Cost::Reflink => (Ok(true), Some(true), BackendKind::Reflink),
            Cost::Copy => (Ok(false), Some(true), BackendKind::Reflink),
            Cost::CopyAcrossFilesystems => (Ok(true), Some(false), BackendKind::Reflink),
            Cost::Virtual => (Ok(false), Some(true), BackendKind::Fuse),
            Cost::Unknown => (Err("no".to_owned()), None, BackendKind::Reflink),
        };
        Capability {
            filesystem: Some(FsType::Ext4),
            reflink,
            same_filesystem: same,
            backend,
            backend_available: true,
            checkout: Some(CheckoutSize {
                files: 6_888,
                bytes: 188 << 20,
            }),
        }
    }

    #[test]
    fn each_cost_is_named_with_what_it_means() {
        let reflink = cap(Cost::Reflink).line();
        assert!(
            reflink.contains("Filesystem ext4 supports reflinks"),
            "{reflink}"
        );
        assert!(reflink.contains("costs only what it changes"), "{reflink}");

        let copy = cap(Cost::Copy).line();
        assert!(copy.contains("cannot reflink"), "{copy}");
        assert!(copy.contains("costs its full size on disk"), "{copy}");
        assert!(copy.contains("6888 files, 188.0 MiB"), "{copy}");
        assert!(copy.contains("ten grafts cost ten times that"), "{copy}");

        let across = cap(Cost::CopyAcrossFilesystems).line();
        assert!(across.contains("another filesystem"), "{across}");
        assert!(across.contains("costs its full size"), "{across}");

        let served = cap(Cost::Virtual).line();
        assert!(served.contains("materialises nothing"), "{served}");

        let unknown = cap(Cost::Unknown).line();
        assert!(unknown.contains("cannot tell whether"), "{unknown}");
    }

    #[test]
    fn json_names_the_cost_and_the_checkout() {
        let json = cap(Cost::Copy).json();
        assert_eq!(json["cost"], "full copy");
        assert_eq!(json["reflink"], false);
        assert_eq!(json["checkout_files"], 6_888);
        assert_eq!(json["checkout_bytes"], 188u64 << 20);
        assert_eq!(json["type"], "ext4");
    }
}
