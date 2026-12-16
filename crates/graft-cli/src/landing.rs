//! What a landing writes (ADR 0080).
//!
//! `graft materialize --branch`, `graft land` and `graft integrate` all end
//! the same way: a commit, or a run of them, on a branch of Root whose tree
//! is the graft's. This is the one place that says what such a commit
//! changed — how many paths, and which were added, modified and deleted —
//! so all three report the same thing, and so a dry run can name the set
//! before anything is written.
//!
//! The count of a landing that happened comes from git's own diff
//! ([`Landing::between`]), and the count of one that has not happened yet
//! comes from the trees it would make ([`Landing::predicted`]);
//! `tests/e2e/materialize.rs` asserts the two agree, so a dry run cannot
//! drift from the run it predicts.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use graft_root::graft::{Change, ChangeKind};

/// The paths one landing writes, in path order.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Landing {
    changes: Vec<Change>,
}

/// How many paths a landing added, modified and deleted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) added: usize,
    pub(crate) modified: usize,
    pub(crate) deleted: usize,
}

impl Landing {
    /// The paths `git diff --name-status --no-renames from to` names: what
    /// landing `to` on `from` writes in `dir`'s repository.
    pub(crate) fn between(dir: &Path, from: &str, to: &str) -> anyhow::Result<Self> {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["diff", "--name-status", "-z", "--no-renames", from, to])
            .output()
            .context("running git diff")?;
        if !out.status.success() {
            bail!(
                "git diff failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let mut fields = out.stdout.split(|b| *b == 0).filter(|f| !f.is_empty());
        let mut changes = Vec::new();
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            let kind = match status.first() {
                Some(b'A') => ChangeKind::Added,
                Some(b'D') => ChangeKind::Deleted,
                // A modification, a typechange or a rename: a path whose
                // content the landing replaces.
                _ => ChangeKind::Modified,
            };
            changes.push(Change {
                path: PathBuf::from(OsStr::from_bytes(path)),
                kind,
            });
        }
        Ok(Self::predicted(changes))
    }

    /// The landing `changes` would write, in path order.
    pub(crate) fn predicted(mut changes: Vec<Change>) -> Self {
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Self { changes }
    }

    /// The paths it writes.
    pub(crate) fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Whether it writes nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// How many paths it adds, modifies and deletes.
    pub(crate) fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for change in &self.changes {
            match change.kind {
                ChangeKind::Added => counts.added += 1,
                ChangeKind::Modified => counts.modified += 1,
                ChangeKind::Deleted => counts.deleted += 1,
            }
        }
        counts
    }

    /// What it writes, for one line of human output: `12 paths (8 added, 3
    /// modified, 1 deleted)`.
    pub(crate) fn summary(&self) -> String {
        let Counts {
            added,
            modified,
            deleted,
        } = self.counts();
        let n = self.changes.len();
        format!(
            "{n} path{} ({added} added, {modified} modified, {deleted} deleted)",
            if n == 1 { "" } else { "s" }
        )
    }

    /// Each path as `git status --short` names it: `A  added/file.txt`.
    pub(crate) fn listing(&self) -> String {
        self.changes.iter().fold(String::new(), |mut text, change| {
            let _ = writeln!(text, "  {}  {}", change.kind.code(), change.path.display());
            text
        })
    }

    /// The landing for `--json`: the counts, and every path with its
    /// status letter.
    pub(crate) fn json(&self) -> serde_json::Value {
        let Counts {
            added,
            modified,
            deleted,
        } = self.counts();
        serde_json::json!({
            "paths": self.changes.len(),
            "added": added,
            "modified": modified,
            "deleted": deleted,
            "changes": self
                .changes
                .iter()
                .map(|c| serde_json::json!({
                    "path": c.path,
                    "status": c.kind.code().to_string(),
                }))
                .collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, kind: ChangeKind) -> Change {
        Change {
            path: PathBuf::from(path),
            kind,
        }
    }

    #[test]
    fn counts_what_each_kind_of_path_does() {
        let landing = Landing::predicted(vec![
            change("b.txt", ChangeKind::Modified),
            change("a.txt", ChangeKind::Added),
            change("c.txt", ChangeKind::Deleted),
        ]);
        assert_eq!(
            landing.counts(),
            Counts {
                added: 1,
                modified: 1,
                deleted: 1
            }
        );
        assert_eq!(
            landing.summary(),
            "3 paths (1 added, 1 modified, 1 deleted)"
        );
        assert_eq!(
            landing.listing(),
            "  A  a.txt\n  M  b.txt\n  D  c.txt\n",
            "paths in path order, not the order they were given"
        );
    }

    #[test]
    fn one_path_is_not_plural() {
        let landing = Landing::predicted(vec![change("a.txt", ChangeKind::Added)]);
        assert_eq!(landing.summary(), "1 path (1 added, 0 modified, 0 deleted)");
        assert_eq!(
            Landing::default().summary(),
            "0 paths (0 added, 0 modified, 0 deleted)"
        );
    }
}
