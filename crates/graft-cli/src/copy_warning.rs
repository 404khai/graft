//! How often `graft new` warns that it copied files instead of reflinking
//! them (`[fs] copy_warning` in `config.toml`).
//!
//! On a filesystem without reflinks (ext4, for one) every graft copies, so
//! the warning would repeat on every `graft new`. By default it is shown
//! once per Root and reason: the reason last warned about is kept in
//! `roots/<root-id>/copy-fallback`, and a graft that copies for the same
//! reason only says so in its counts line. A different reason (Root moved
//! to another filesystem, say) warns again. `graft doctor` always reports
//! reflink support.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use graft_core::CopyWarning;
use graft_fs::{CopyNotice, CopyNotifier};

use crate::Environment;

/// File in a Root's directory holding the copy reason last warned about.
pub(crate) const FILE_NAME: &str = "copy-fallback";

/// Decides, per reason, whether a copy fallback is worth a warning. Clones
/// share one record, so cloners on several threads warn at most once.
#[derive(Clone)]
pub(crate) struct Gate {
    mode: CopyWarning,
    file: Arc<PathBuf>,
    noted: Arc<Mutex<Option<String>>>,
}

impl Gate {
    /// The gate for the Root whose directory is `root_dir`.
    pub(crate) fn new(env: &Environment, root_dir: &Path) -> Self {
        let mode = env
            .config
            .as_ref()
            .and_then(|c| c.as_ref().ok())
            .map(|c| c.fs.copy_warning)
            .unwrap_or_default();
        let noted = match mode {
            CopyWarning::Once => noted(root_dir),
            CopyWarning::Always | CopyWarning::Never => None,
        };
        Self {
            mode,
            file: Arc::new(root_dir.join(FILE_NAME)),
            noted: Arc::new(Mutex::new(noted)),
        }
    }

    /// What to append to a warning this gate let through: in `once` mode,
    /// that it will not repeat and how to change that.
    pub(crate) fn hint(&self) -> &'static str {
        match self.mode {
            CopyWarning::Once => {
                " Later grafts of this Root that copy for this reason say so only in their counts; \
                 set [fs] copy_warning in config.toml to change that."
            }
            CopyWarning::Always | CopyWarning::Never => "",
        }
    }

    /// Whether to warn about copying because of `reason`. In `once` mode a
    /// `true` also records the reason, so the next call (in this or a later
    /// command) for the same reason says `false`.
    pub(crate) fn warn(&self, reason: &str) -> bool {
        match self.mode {
            CopyWarning::Always => true,
            CopyWarning::Never => false,
            CopyWarning::Once => {
                let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
                if noted.as_deref() == Some(reason) {
                    return false;
                }
                // Best effort: failing to remember only means warning again.
                let _ = std::fs::write(self.file.as_ref(), reason);
                *noted = Some(reason.to_owned());
                true
            }
        }
    }

    /// Warns on stderr, before any file is written, that a graft's checkout
    /// of `files` files (`bytes`) will be copied because of `reason`.
    /// Returns whether it said so, so the caller knows the copy has already
    /// been announced and need not attach a notifier for the same tree.
    pub(crate) fn notice_copy(&self, reason: &str, files: u64, bytes: u64) -> bool {
        if !self.warn(reason) {
            return false;
        }
        let n = CopyNotice {
            reason,
            files,
            bytes,
        };
        let line = message(None, &n, self.hint());
        let _ = writeln!(std::io::stderr(), "graft: warning: {line}");
        true
    }

    /// A notifier that warns on stderr, as soon as a cloner knows it will
    /// copy, what the copy costs: for a graft's checkout when `what` is
    /// `None`, else for `what` (a layer or a cloned directory).
    pub(crate) fn notifier(&self, what: Option<String>) -> CopyNotifier {
        let gate = self.clone();
        CopyNotifier::new(move |n| {
            if gate.warn(n.reason) {
                let line = message(what.as_deref(), n, gate.hint());
                let _ = writeln!(std::io::stderr(), "graft: warning: {line}");
            }
        })
    }
}

/// The warning for `notice`.
fn message(what: Option<&str>, n: &CopyNotice<'_>, hint: &str) -> String {
    let size = graft_fs::human_bytes(n.bytes);
    let reason = n.reason;
    match what {
        None => format!(
            "copying {} files ({size}) instead of reflinking them: {reason}. \
             This graft uses its full size on disk.{hint}",
            n.files
        ),
        Some(what) => format!(
            "copying {what} ({} files, {size}) instead of reflinking it: {reason}. \
             It uses its full size on disk.{hint}",
            n.files
        ),
    }
}

/// The copy reason last warned about for the Root at `root_dir`, if any.
pub(crate) fn noted(root_dir: &Path) -> Option<String> {
    std::fs::read_to_string(root_dir.join(FILE_NAME))
        .ok()
        .filter(|r| !r.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(mode: Option<&str>) -> (tempfile::TempDir, Environment) {
        let dir = tempfile::tempdir().unwrap();
        let config = mode.map(|m| {
            Ok(graft_core::Config::parse(&format!("[fs]\ncopy_warning = \"{m}\"\n")).unwrap())
        });
        let home = graft_core::GraftHome::from_path(dir.path());
        (
            dir,
            Environment {
                home,
                config,
                root: None,
            },
        )
    }

    #[test]
    fn once_warns_per_reason_and_remembers_across_gates() {
        let (dir, env) = env(None);
        let gate = Gate::new(&env, dir.path());
        assert!(gate.hint().contains("[fs] copy_warning"));
        assert!(gate.warn("ext4 does not support reflinks"));
        assert!(!gate.warn("ext4 does not support reflinks"));
        assert_eq!(
            noted(dir.path()).as_deref(),
            Some("ext4 does not support reflinks")
        );
        let later = Gate::new(&env, dir.path());
        assert!(!later.warn("ext4 does not support reflinks"));
        assert!(later.warn("different filesystems"));
        assert!(!later.warn("different filesystems"));
        assert!(Gate::new(&env, dir.path()).warn("ext4 does not support reflinks"));
    }

    #[test]
    fn always_and_never_ignore_and_keep_no_record() {
        let (dir, always) = env(Some("always"));
        let gate = Gate::new(&always, dir.path());
        assert!(gate.warn("r"));
        assert!(gate.warn("r"));
        assert_eq!(gate.hint(), "");
        let (_, never) = env(Some("never"));
        assert!(!Gate::new(&never, dir.path()).warn("r"));
        assert_eq!(noted(dir.path()), None);
    }

    #[test]
    fn an_invalid_config_falls_back_to_once() {
        let (dir, mut env) = env(None);
        env.config = Some(Err(graft_core::GraftError::io(
            "reading",
            dir.path(),
            std::io::Error::other("x"),
        )));
        let gate = Gate::new(&env, dir.path());
        assert!(gate.warn("r"));
        assert!(!gate.warn("r"));
    }

    #[test]
    fn messages_name_the_cost() {
        let n = CopyNotice {
            reason: "ext4 does not support reflinks",
            files: 1200,
            bytes: 3 << 20,
        };
        let tree = message(None, &n, "");
        assert!(
            tree.starts_with("copying 1200 files (3.0 MiB) instead of reflinking them: ext4"),
            "{tree}"
        );
        assert!(tree.contains("full size on disk"), "{tree}");
        let layer = message(Some("layer node_modules"), &n, " hint");
        assert!(
            layer.starts_with("copying layer node_modules (1200 files, 3.0 MiB) instead"),
            "{layer}"
        );
        assert!(layer.ends_with(" hint"), "{layer}");
    }

    #[test]
    fn clones_share_what_was_noted() {
        let (dir, env) = env(None);
        let gate = Gate::new(&env, dir.path());
        assert!(gate.clone().warn("r"));
        assert!(!gate.warn("r"));
    }
}
