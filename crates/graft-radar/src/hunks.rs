//! Hunk detail for an overlap: which base lines each graft changes in the
//! file both touched.
//!
//! A path overlap says two grafts changed the same file, which is not the
//! same as changing the same lines: one may edit line 247 while the other
//! edits lines 14 and 200–215, and the merge is clean. [`detail`] names the
//! ranges each side rewrites (as `graft diff` groups them, without context
//! lines) and says whether they meet, so `graft radar` answers "do these
//! collide" from its own output.

use graft_root::graft::{LineRange, changed_line_ranges};

use crate::FileChange;

/// Whether two grafts' hunks in one file meet, from the lines alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Both wrote the same bytes: nothing to merge.
    Identical,
    /// A binary file, where line ranges say nothing about a collision.
    Binary,
    /// Different regions of the file.
    Disjoint,
    /// The same lines, an overlapping block, or a file only one side has a
    /// base version of.
    Overlaps,
}

impl Verdict {
    /// The word shown in the report and in JSON.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Identical => "identical",
            Self::Binary => "binary",
            Self::Disjoint => "disjoint",
            Self::Overlaps => "overlaps",
        }
    }
}

/// One graft's hunks in a shared file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct GraftHunks {
    /// The graft's name.
    pub graft: String,
    /// How many hunks it changes, which is `ranges.len()` unless the file
    /// is binary.
    pub count: usize,
    /// The file is binary on one side, so there are no line ranges.
    pub binary: bool,
    /// The graft added the file: it has no base version.
    pub added: bool,
    /// The graft deleted it.
    pub deleted: bool,
    /// The base lines it rewrites, one range per run of changed lines.
    pub ranges: Vec<LineRange>,
}

impl GraftHunks {
    /// The hunks of one graft's change to `change`'s file.
    #[must_use]
    pub fn of(graft: &str, change: &FileChange) -> Self {
        let ranges = changed_line_ranges(change.old.as_deref(), change.new.as_deref());
        Self {
            graft: graft.to_owned(),
            count: ranges.as_ref().map_or(0, Vec::len),
            binary: ranges.is_none(),
            added: change.old.is_none(),
            deleted: change.new.is_none(),
            ranges: ranges.unwrap_or_default(),
        }
    }
}

/// Two grafts' hunks in one file, and what they mean together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct FileHunks {
    /// Whether the hunks meet.
    pub verdict: Verdict,
    /// One entry per graft, in the order the overlap names them.
    pub grafts: [GraftHunks; 2],
}

/// What `names`' changes to the file they both touch mean together.
#[must_use]
pub fn detail(names: [&str; 2], changes: [&FileChange; 2]) -> FileHunks {
    let [a, b] = changes;
    let hunks = [GraftHunks::of(names[0], a), GraftHunks::of(names[1], b)];
    let verdict = if a.new == b.new {
        Verdict::Identical
    } else if hunks[0].binary || hunks[1].binary {
        Verdict::Binary
    } else if hunks[0].added || hunks[1].added || hunks[0].deleted || hunks[1].deleted {
        // A side with no base version, or deleting the file, meets every
        // change to it: there is no common text to merge with.
        Verdict::Overlaps
    } else if hunks[0]
        .ranges
        .iter()
        .any(|x| hunks[1].ranges.iter().any(|y| x.overlaps(*y)))
    {
        Verdict::Overlaps
    } else {
        Verdict::Disjoint
    };
    FileHunks {
        verdict,
        grafts: hunks,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::path::PathBuf;

    fn base() -> Vec<u8> {
        (1..=300)
            .map(|n| format!("line {n}\n"))
            .fold(String::new(), |mut text, line| {
                text.push_str(&line);
                text
            })
            .into()
    }

    /// A change to `base()` where each `(line, text)` replaces one line.
    fn change(edits: &[(usize, &str)], delete: bool) -> FileChange {
        let base = base();
        let mut lines: Vec<String> = String::from_utf8(base.clone())
            .unwrap()
            .lines()
            .map(|l| format!("{l}\n"))
            .collect();
        for (line, text) in edits {
            lines[line - 1] = (*text).to_owned();
        }
        FileChange {
            path: PathBuf::from("web/src/docs/Docs.tsx"),
            old: Some(base),
            new: if delete {
                None
            } else {
                Some(lines.concat().into_bytes())
            },
        }
    }

    fn verdict(a: &[(usize, &str)], b: &[(usize, &str)]) -> Verdict {
        detail(
            ["no-orbs", "studio-eyes"],
            [&change(a, false), &change(b, false)],
        )
        .verdict
    }

    #[test]
    fn one_files_far_apart_edits_are_disjoint() {
        assert_eq!(
            verdict(
                &[(247, "no orbs\n"), (248, "no orbs\n")],
                &[(14, "s\n"), (201, "s\n"), (202, "s\n"), (203, "s\n")]
            ),
            Verdict::Disjoint
        );
    }

    #[test]
    fn the_same_line_is_an_overlap() {
        assert_eq!(verdict(&[(247, "a\n")], &[(247, "b\n")]), Verdict::Overlaps);
    }

    #[test]
    fn a_shared_line_at_the_edge_of_a_block_is_an_overlap() {
        assert_eq!(
            verdict(&[(14, "a\n"), (15, "a\n"), (16, "a\n")], &[(16, "b\n")]),
            Verdict::Overlaps
        );
        assert_eq!(
            verdict(&[(14, "a\n"), (15, "a\n"), (16, "a\n")], &[(17, "b\n")]),
            Verdict::Disjoint,
            "the next line is not the same line"
        );
    }

    #[test]
    fn deletion_meets_every_change_and_two_deletions_are_identical() {
        let a = change(&[], true);
        let b = change(&[(247, "x\n")], false);
        assert_eq!(detail(["a", "b"], [&a, &b]).verdict, Verdict::Overlaps);
        assert_eq!(
            detail(["a", "b"], [&a, &change(&[], true)]).verdict,
            Verdict::Identical
        );
    }

    #[test]
    fn an_addition_meets_every_change_and_equal_bytes_are_identical() {
        let added = FileChange {
            path: PathBuf::from("new.txt"),
            old: None,
            new: Some(b"one\n".to_vec()),
        };
        let edited = change(&[(1, "one\n")], false);
        assert_eq!(
            detail(["a", "b"], [&added, &edited]).verdict,
            Verdict::Overlaps
        );
        let same = FileChange {
            path: PathBuf::from("new.txt"),
            old: None,
            new: Some(b"one\n".to_vec()),
        };
        assert_eq!(
            detail(["a", "b"], [&added, &same]).verdict,
            Verdict::Identical
        );
    }

    #[test]
    fn binary_files_report_no_line_ranges() {
        let a = FileChange {
            path: PathBuf::from("logo.png"),
            old: Some(b"\x89PNG\0one".to_vec()),
            new: Some(b"\x89PNG\0two".to_vec()),
        };
        let b = FileChange {
            new: Some(b"\x89PNG\0three".to_vec()),
            ..a.clone()
        };
        let found = detail(["a", "b"], [&a, &b]);
        assert_eq!(found.verdict, Verdict::Binary);
        assert_eq!(found.grafts[0].count, 0);
        assert!(found.grafts[0].binary);
        assert_eq!(found.grafts[0].ranges, []);
    }

    #[test]
    fn hunk_counts_and_ranges_come_from_each_side() {
        let found = detail(
            ["no-orbs", "studio-eyes"],
            [
                &change(&[(247, "a\n"), (248, "a\n")], false),
                &change(&[(14, "b\n"), (201, "b\n")], false),
            ],
        );
        assert_eq!(found.grafts[0].graft, "no-orbs");
        assert_eq!(found.grafts[0].count, 1);
        assert_eq!(
            found.grafts[0].ranges,
            [LineRange {
                start: 247,
                end: 248
            }]
        );
        assert_eq!(found.grafts[1].count, 2);
        assert_eq!(
            found.grafts[1].ranges,
            [
                LineRange { start: 14, end: 14 },
                LineRange {
                    start: 201,
                    end: 201
                }
            ]
        );
    }
}
