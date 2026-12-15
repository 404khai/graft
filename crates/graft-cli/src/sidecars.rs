//! Sidecar files a deletion leaves behind (ADR 0048).
//!
//! Deleting `game/foo.gd` does not delete `game/foo.gd.uid`, so a landing
//! or a rebase that removes a file leaves the tree holding a tracked file
//! named after a file that is gone — Godot's `.uid`, Unity's `.meta`, an
//! editor's `.orig`. The sidecar is recognised by its name: it sits in the
//! same directory and is the deleted file's name plus a dot and a suffix.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The files `deleted` leads behind in `dir`: present entries whose name is
/// a deleted file's name plus `.` and a suffix, in the same directory.
///
/// Paths in `changed` are never candidates: the change set decided about
/// them itself, and `allowed` filters the rest (a git-backed tree drops
/// only tracked files, never an untracked one). Only files and symlinks
/// count, never directories.
pub(crate) fn left_behind(
    dir: &Path,
    deleted: &BTreeSet<PathBuf>,
    changed: &BTreeSet<PathBuf>,
    allowed: impl Fn(&Path) -> bool,
) -> Vec<(PathBuf, PathBuf)> {
    let mut listings: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for path in deleted {
        let Some(parent) = path.parent() else {
            continue;
        };
        let Some(name) = path.file_name() else {
            continue;
        };
        let mut prefix = name.to_os_string();
        prefix.push(".");
        let entries = listings.entry(parent.to_path_buf()).or_insert_with(|| {
            read_dir_names(&dir.join(parent))
                .into_iter()
                .map(|n| parent.join(n))
                .collect()
        });
        for candidate in entries.iter() {
            let Some(candidate_name) = candidate.file_name() else {
                continue;
            };
            if candidate_name
                .as_encoded_bytes()
                .starts_with(prefix.as_encoded_bytes())
                && !deleted.contains(candidate)
                && !changed.contains(candidate)
                && allowed(candidate)
            {
                out.insert(candidate.clone(), path.clone());
            }
        }
    }
    out.into_iter().collect()
}

/// The names in `dir` that are files or symlinks; a missing directory has
/// none.
fn read_dir_names(dir: &Path) -> Vec<std::ffi::OsString> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| !e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name())
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn touch(dir: &Path, path: &str) -> PathBuf {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "x").unwrap();
        path
    }

    fn set(paths: &[PathBuf]) -> BTreeSet<PathBuf> {
        paths.iter().cloned().collect()
    }

    #[test]
    fn finds_the_suffix_files_of_a_deleted_path() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let script = touch(dir, "game/foo.gd");
        let uid = touch(dir, "game/foo.gd.uid");
        touch(dir, "game/foo.gd.import.orig");
        touch(dir, "game/foo.gdb");
        touch(dir, "game/bar.gd");
        touch(dir, "other/foo.gd.uid");
        let all = |_: &Path| true;
        let pairs = |found: Vec<(PathBuf, PathBuf)>| -> Vec<PathBuf> {
            found.into_iter().map(|(sidecar, _)| sidecar).collect()
        };
        assert_eq!(
            pairs(left_behind(
                dir,
                &set(std::slice::from_ref(&script)),
                &set(&[]),
                all
            )),
            vec![dir.join("game/foo.gd.import.orig"), uid.clone()]
        );
        // Nothing beside a path with no suffix file left behind.
        assert_eq!(
            left_behind(dir, &set(&[dir.join("game/bar.gd")]), &set(&[]), all),
            Vec::new()
        );
        // The change set's own files are never candidates.
        assert_eq!(
            pairs(left_behind(
                dir,
                &set(std::slice::from_ref(&script)),
                &set(std::slice::from_ref(&uid)),
                all
            )),
            vec![dir.join("game/foo.gd.import.orig")]
        );
        // Each sidecar names the file it belongs to.
        assert!(
            left_behind(dir, &set(&[script]), &set(&[]), all)
                .contains(&(uid, dir.join("game/foo.gd")))
        );
        // `allowed` keeps a tree's own files out.
        assert_eq!(
            left_behind(dir, &set(&[dir.join("game/foo.gd")]), &set(&[]), |_| false),
            Vec::new()
        );
    }

    #[test]
    fn a_deleted_sibling_is_not_left_behind() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let script = touch(dir, "foo.gd");
        let uid = touch(dir, "foo.gd.uid");
        let all = |_: &Path| true;
        assert_eq!(
            left_behind(dir, &set(&[script, uid]), &set(&[]), all),
            Vec::new()
        );
        assert_eq!(
            left_behind(dir, &set(&[dir.join("gone")]), &set(&[]), all),
            Vec::new()
        );
    }

    #[test]
    fn skips_directories() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let script = touch(dir, "asset");
        std::fs::create_dir_all(dir.join("asset.d")).unwrap();
        assert_eq!(
            left_behind(dir, &set(&[script]), &set(&[]), |_| true),
            Vec::new()
        );
    }
}
