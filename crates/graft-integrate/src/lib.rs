//! Integrate: landing grafts into Root (ADR 0017).
//!
//! This crate holds the file-level merge that the integrate queue and
//! `graft rebase` use: for each file a graft changed, combine Root's
//! current version ("ours") with the graft's ("theirs") against the
//! graft's base. The cheapest method that works wins: take the side that
//! changed, then `git merge-file` (with `--union` for a path whose
//! `merge` attribute is `union`), then Mergiraf's structural merge.
//! Anything left is a conflict, with git's conflict markers when both
//! sides still have the file. A file one side deleted and the other
//! changed keeps the change ([`Merged::Kept`], ADR 0054).
//!
//! The queue itself, the test gate and landing live in the CLI.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// How a file was merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Only one side changed it (or both made the same change).
    Taken,
    /// `git merge-file`, line by line.
    Line,
    /// Mergiraf, by syntax tree.
    Structural,
}

/// The result of merging one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merged {
    /// Merged: the new contents, or `None` if the file is deleted.
    Clean {
        /// The merged contents (`None`: deleted).
        contents: Option<Vec<u8>>,
        /// How.
        method: Method,
    },
    /// One side deleted the file and the other changed it: the change was
    /// kept (ADR 0054), so this is a merge rather than a conflict.
    Kept {
        /// The surviving, changed version.
        contents: Vec<u8>,
        /// Which side deleted it.
        side: DeletedIn,
    },
    /// Not merged.
    Conflict {
        /// The file with conflict markers, when both sides still have it.
        markers: Option<Vec<u8>>,
        /// Why, for people. Says only what happened: a tool that was not
        /// tried is never named as a cause.
        reason: String,
    },
}

/// The side that deleted a file the other side changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletedIn {
    /// The graft deleted it; Root's changed version is kept.
    Graft,
    /// Root deleted it; the graft's changed version is kept.
    Root,
}

impl DeletedIn {
    /// Which side deleted the file and which changed it, for people.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Graft => "deleted in the graft, changed in Root",
            Self::Root => "deleted in Root, changed in the graft",
        }
    }
}

/// How many times each line of `bytes` appears, newline included.
fn line_counts(bytes: &[u8]) -> std::collections::HashMap<&[u8], usize> {
    let mut counts = std::collections::HashMap::new();
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        *counts.entry(line).or_default() += 1;
    }
    counts
}

/// Whether merging lost what the target ("ours") changed since the base:
/// lines it added that the merged contents no longer have, lines it removed
/// that the merge brought back, or a file it deleted that the merge restored.
///
/// `None` contents mean the file is absent from that side. Files with NUL
/// bytes are compared whole, since line counts mean nothing for them.
#[must_use]
pub fn lost_target_changes(
    base: Option<&[u8]>,
    ours: Option<&[u8]>,
    merged: Option<&[u8]>,
) -> bool {
    if ours == base {
        return false;
    }
    if ours.is_none() {
        // The target deleted the file; a landing that keeps it drops that.
        return merged.is_some();
    }
    let Some(merged) = merged else {
        return true;
    };
    let ours = ours.unwrap_or_default();
    let base = base.unwrap_or_default();
    if merged == ours {
        return false;
    }
    if [base, ours, merged].iter().any(|b| b.contains(&0)) {
        return true;
    }
    let (base, ours, merged) = (line_counts(base), line_counts(ours), line_counts(merged));
    let look = |m: &std::collections::HashMap<&[u8], usize>, line: &[u8]| {
        m.get(line).copied().unwrap_or(0)
    };
    ours.iter().any(|(line, &have)| {
        // The target added copies of `line` (or had fewer removed) and the
        // result does not hold them.
        have > look(&base, line) && look(&merged, line) < have
    }) || base.iter().any(|(line, &had)| {
        // The target removed copies of `line` and the result restored them.
        had > look(&ours, line) && look(&merged, line) > look(&ours, line)
    })
}

/// Errors running the merge tools.
#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    /// A scratch file could not be written or read.
    #[error("{action} {}: {source}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// The path.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A tool failed for a reason other than conflicts.
    #[error("{tool} failed: {message}")]
    Tool {
        /// The tool.
        tool: &'static str,
        /// What it said.
        message: String,
    },
}

/// The environment variable naming the Mergiraf binary.
pub const MERGIRAF_ENV: &str = "GRAFT_MERGIRAF";

/// Merges files, with Mergiraf if it is available.
#[derive(Debug, Clone)]
pub struct Merger {
    mergiraf: Option<PathBuf>,
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Whether `path` is configured `merge=union` in the worktree at `dir`, as
/// git's own merge would read it. Without a worktree, or when git cannot
/// say, the answer is no.
fn union_attribute(dir: &Path, path: &Path) -> bool {
    if !dir.join(".git").exists() {
        return false;
    }
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["check-attr", "merge", "--"])
        .arg(path)
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.rsplit_once(':')
        .is_some_and(|(_, value)| value.trim() == "union")
}

impl Merger {
    /// A merger using Mergiraf from `$GRAFT_MERGIRAF` or `PATH`, if any.
    #[must_use]
    pub fn detect() -> Self {
        let mergiraf = std::env::var_os(MERGIRAF_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| find_on_path("mergiraf"));
        Self { mergiraf }
    }

    /// A merger that never uses Mergiraf.
    #[must_use]
    pub fn line_only() -> Self {
        Self { mergiraf: None }
    }

    /// The Mergiraf binary, if one is used.
    #[must_use]
    pub fn mergiraf(&self) -> Option<&Path> {
        self.mergiraf.as_deref()
    }

    /// Merges `path`: `base` is the graft's base version, `ours` Root's
    /// current one, `theirs` the graft's (`None`: absent). Scratch files go
    /// in `scratch`, which must exist and is left empty.
    ///
    /// A file one side deleted and the other changed is not a conflict: the
    /// change wins ([`Merged::Kept`], ADR 0054). It is only reached when
    /// the surviving side really changed the file, since a deletion against
    /// an untouched file takes the deletion above.
    ///
    /// # Errors
    ///
    /// I/O errors in `scratch`, or a merge tool failing other than by
    /// reporting conflicts.
    pub fn merge(
        &self,
        path: &Path,
        base: Option<&[u8]>,
        ours: Option<&[u8]>,
        theirs: Option<&[u8]>,
        scratch: &Path,
    ) -> Result<Merged, MergeError> {
        let taken = |contents: Option<&[u8]>| Merged::Clean {
            contents: contents.map(<[u8]>::to_vec),
            method: Method::Taken,
        };
        if ours == theirs || theirs == base {
            return Ok(taken(ours));
        }
        if ours == base {
            return Ok(taken(theirs));
        }
        let (ours, theirs) = match (ours, theirs) {
            (Some(ours), None) => {
                return Ok(Merged::Kept {
                    contents: ours.to_vec(),
                    side: DeletedIn::Graft,
                });
            }
            (None, Some(theirs)) => {
                return Ok(Merged::Kept {
                    contents: theirs.to_vec(),
                    side: DeletedIn::Root,
                });
            }
            (Some(ours), Some(theirs)) => (ours, theirs),
            // `ours == theirs` above, so both absent was taken already.
            (None, None) => unreachable!("both sides absent is a taken deletion"),
        };
        let base = base.unwrap_or_default();
        let dir = scratch.join(".graft-merge");
        let io = |action, path: &Path| {
            let path = path.to_owned();
            move |source| MergeError::Io {
                action,
                path,
                source,
            }
        };
        std::fs::create_dir_all(&dir).map_err(io("creating", &dir))?;
        // Keep the extension so Mergiraf can tell the language.
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let files: Vec<PathBuf> = ["ours", "base", "theirs"]
            .iter()
            .map(|n| dir.join(format!("{n}{ext}")))
            .collect();
        let union = union_attribute(scratch, path);
        let result = self.run_tools(&dir, &ext, &files, [ours, base, theirs], union);
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    /// Writes the three versions to `files` and runs `git merge-file`, then
    /// Mergiraf on a conflict.
    fn run_tools(
        &self,
        dir: &Path,
        ext: &str,
        files: &[PathBuf],
        contents: [&[u8]; 3],
        union: bool,
    ) -> Result<Merged, MergeError> {
        let io = |action, path: &Path| {
            let path = path.to_owned();
            move |source| MergeError::Io {
                action,
                path,
                source,
            }
        };
        for (f, c) in files.iter().zip(contents) {
            std::fs::write(f, c).map_err(io("writing", f))?;
        }
        let out = Command::new("git")
            .args([
                "merge-file",
                "-p",
                "-L",
                "Root",
                "-L",
                "base",
                "-L",
                "graft",
            ])
            .args(if union { Some("--union") } else { None })
            .args(files)
            .output()
            .map_err(|e| MergeError::Tool {
                tool: "git merge-file",
                message: e.to_string(),
            })?;
        match out.status.code() {
            Some(0) => {
                return Ok(Merged::Clean {
                    contents: Some(out.stdout),
                    method: Method::Line,
                });
            }
            Some(n) if n > 0 => {}
            _ => {
                return Err(MergeError::Tool {
                    tool: "git merge-file",
                    message: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
                });
            }
        }
        let markers = out.stdout;
        if let Some(m) = &self.mergiraf {
            let merged = dir.join(format!("merged{ext}"));
            // Mergiraf keeps a record of each merge in its data directory;
            // keep it in the scratch directory, never in the user's home.
            let status = Command::new(m)
                .env("XDG_DATA_HOME", dir.join("mergiraf-data"))
                .arg("merge")
                .args([&files[1], &files[0], &files[2]])
                .arg("-o")
                .arg(&merged)
                .output()
                .map_err(|e| MergeError::Tool {
                    tool: "mergiraf",
                    message: e.to_string(),
                })?;
            if status.status.success() {
                let contents = std::fs::read(&merged).map_err(io("reading", &merged))?;
                return Ok(Merged::Clean {
                    contents: Some(contents),
                    method: Method::Structural,
                });
            }
            return Ok(Merged::Conflict {
                markers: Some(markers),
                reason: "conflicts neither a line merge nor Mergiraf resolved".to_owned(),
            });
        }
        Ok(Merged::Conflict {
            markers: Some(markers),
            reason: "conflicts a line merge could not resolve".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn merge(base: &str, ours: &str, theirs: &str) -> Merged {
        let dir = tempfile::tempdir().unwrap();
        let m = Merger::line_only()
            .merge(
                Path::new("f.txt"),
                Some(base.as_bytes()),
                Some(ours.as_bytes()),
                Some(theirs.as_bytes()),
                dir.path(),
            )
            .unwrap();
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "scratch left"
        );
        m
    }

    #[test]
    fn takes_the_changed_side() {
        assert_eq!(
            merge("a\n", "a\n", "b\n"),
            Merged::Clean {
                contents: Some(b"b\n".to_vec()),
                method: Method::Taken
            }
        );
        assert_eq!(
            merge("a\n", "c\n", "a\n"),
            Merged::Clean {
                contents: Some(b"c\n".to_vec()),
                method: Method::Taken
            }
        );
    }

    #[test]
    fn merges_lines_and_reports_conflicts() {
        assert_eq!(
            merge("1\n2\n3\n", "ONE\n2\n3\n", "1\n2\nTHREE\n"),
            Merged::Clean {
                contents: Some(b"ONE\n2\nTHREE\n".to_vec()),
                method: Method::Line
            }
        );
        let Merged::Conflict { markers, reason } = merge("1\n", "2\n", "3\n") else {
            panic!("expected a conflict");
        };
        let markers = String::from_utf8(markers.unwrap()).unwrap();
        assert!(
            markers.contains("<<<<<<< Root") && markers.contains(">>>>>>> graft"),
            "{markers}"
        );
        // The reason says what happened, not which tool was missing.
        assert_eq!(reason, "conflicts a line merge could not resolve");
    }

    #[test]
    fn a_union_attribute_merges_conflicting_lines_like_git_would() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join(".gitattributes"), "f.txt merge=union\n").unwrap();
        let init = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(init.success(), "git init");
        let merged = Merger::line_only()
            .merge(
                Path::new("f.txt"),
                Some(b"A\nB\nC\n"),
                Some(b"A1\nB\nC\n"),
                Some(b"A2\nB\nC\n"),
                &repo,
            )
            .unwrap();
        assert_eq!(
            merged,
            Merged::Clean {
                contents: Some(b"A1\nA2\nB\nC\n".to_vec()),
                method: Method::Line
            }
        );
        // Without the attribute the same change still conflicts.
        let other = dir.path().join("plain");
        std::fs::create_dir_all(&other).unwrap();
        assert!(matches!(
            Merger::line_only()
                .merge(
                    Path::new("f.txt"),
                    Some(b"A\nB\nC\n"),
                    Some(b"A1\nB\nC\n"),
                    Some(b"A2\nB\nC\n"),
                    &other,
                )
                .unwrap(),
            Merged::Conflict { .. }
        ));
    }

    #[test]
    fn target_changes_lost_when_a_merge_drops_them() {
        // Nothing the target changed: never a loss.
        assert!(!lost_target_changes(
            Some(b"a\n"),
            Some(b"a\n"),
            Some(b"b\n")
        ));
        // The target added a line and the merge kept it.
        assert!(!lost_target_changes(
            Some(b"a\n"),
            Some(b"a\nb\n"),
            Some(b"a\nb\nc\n")
        ));
        // The target added a line the merge does not have.
        assert!(lost_target_changes(
            Some(b"a\n"),
            Some(b"a\nb\n"),
            Some(b"a\nc\n")
        ));
        // The target removed a line the merge brought back.
        assert!(lost_target_changes(
            Some(b"a\nb\n"),
            Some(b"a\n"),
            Some(b"a\nb\nc\n")
        ));
        // The merge deleted the file the target changed.
        assert!(lost_target_changes(Some(b"a\n"), Some(b"a\nb\n"), None));
        // The target deleted the file and the merge keeps it.
        assert!(lost_target_changes(Some(b"a\n"), None, Some(b"a\nb\n")));
        assert!(!lost_target_changes(Some(b"a\n"), None, None));
        // A new file in the graft, absent on both sides before.
        assert!(!lost_target_changes(None, None, Some(b"new\n")));
        // Duplicate lines count by how many copies are left.
        assert!(!lost_target_changes(
            Some(b"a\n"),
            Some(b"a\na\n"),
            Some(b"a\na\n")
        ));
        assert!(lost_target_changes(
            Some(b"a\n"),
            Some(b"a\na\n"),
            Some(b"a\n")
        ));
    }

    /// Runs only where Mergiraf is installed (`$GRAFT_MERGIRAF` or `PATH`).
    #[test]
    fn mergiraf_resolves_what_a_line_merge_cannot() {
        let m = Merger::detect();
        if m.mergiraf().is_none() {
            assert_ne!(
                std::env::var("GRAFT_TEST_MERGIRAF").as_deref(),
                Ok("1"),
                "GRAFT_TEST_MERGIRAF=1 but no mergiraf in $GRAFT_MERGIRAF or PATH"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let base = "pub struct Config {\n    pub name: String,\n}\n";
        let ours = "pub struct Config {\n    pub name: String,\n    pub port: u16,\n}\n";
        let theirs = "pub struct Config {\n    pub name: String,\n    pub verbose: bool,\n}\n";
        let merged = m
            .merge(
                Path::new("src/config.rs"),
                Some(base.as_bytes()),
                Some(ours.as_bytes()),
                Some(theirs.as_bytes()),
                dir.path(),
            )
            .unwrap();
        let Merged::Clean { contents, method } = merged else {
            panic!("expected a clean merge, got {merged:?}");
        };
        assert_eq!(method, Method::Structural);
        let text = String::from_utf8(contents.unwrap()).unwrap();
        assert!(
            text.contains("pub port: u16,") && text.contains("pub verbose: bool,"),
            "{text}"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "scratch left"
        );
    }

    #[test]
    fn delete_against_change_keeps_the_change() {
        let dir = tempfile::tempdir().unwrap();
        let m = Merger::line_only()
            .merge(Path::new("f"), Some(b"a"), Some(b"b"), None, dir.path())
            .unwrap();
        assert_eq!(
            m,
            Merged::Kept {
                contents: b"b".to_vec(),
                side: DeletedIn::Graft
            }
        );
        let m = Merger::line_only()
            .merge(Path::new("f"), Some(b"a"), None, Some(b"b"), dir.path())
            .unwrap();
        assert_eq!(
            m,
            Merged::Kept {
                contents: b"b".to_vec(),
                side: DeletedIn::Root
            }
        );
        assert_eq!(
            Merger::line_only()
                .merge(Path::new("f"), Some(b"a"), Some(b"a"), None, dir.path())
                .unwrap(),
            Merged::Clean {
                contents: None,
                method: Method::Taken
            }
        );
        assert_eq!(
            Merger::line_only()
                .merge(Path::new("f"), Some(b"a"), None, None, dir.path())
                .unwrap(),
            Merged::Clean {
                contents: None,
                method: Method::Taken
            }
        );
    }
}
