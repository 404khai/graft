//! `graft radar --forecast`: which grafts would conflict if integrated.
//!
//! Radar compares each graft's changes with its base: the same path, or the
//! same symbol. A forecast answers the question `graft integrate` asks —
//! would these land together — without a scratch checkout, a `[radar] test`
//! command or a `graft trust` approval. It replays the grafts in the order
//! they would land, merging every change onto the target's head with the
//! same [`Merger`] `graft integrate` uses, in memory.
//!
//! Files come from each graft's changes (what `graft diff` shows), never
//! from the graft's directory, so no graft, Root ref or working tree is
//! written. The only writes are the merge tools' scratch files, removed
//! again before the command returns.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use graft_core::{CommitId, GraftId, GraftState};
use graft_integrate::{Merged, Merger, Method};
use graft_radar::Level;
use graft_root::Repo;
use graft_root::graft::FileDiff;
use graft_store::GraftRecord;

use crate::grafts::{Ctx, find, parse_name};
use crate::radar::{Row, row_text};
use crate::{Output, integrate};

/// A symlink's mode in a git tree.
const SYMLINK: u32 = 0o120_000;

/// Every path's version as the replay has it, `None` for deleted.
type Versions = BTreeMap<PathBuf, Option<Vec<u8>>>;

/// Each path's versions as the grafts that changed it left them, in order.
type Written = BTreeMap<PathBuf, Vec<(String, Option<Vec<u8>>)>>;

/// A graft's changes, with the contents they would land.
struct Candidate {
    /// Its name.
    graft: String,
    /// Its base is the target's head, so its base versions are already the
    /// target's versions and nothing is read from Root.
    at_target: bool,
    /// What it changed.
    files: Vec<FileDiff>,
}

/// The branch grafts land on, and its head.
struct Target {
    branch: String,
    head: CommitId,
}

/// The target an unqualified `graft integrate` lands on: `[integrate]
/// branch`, else the branch Root has checked out, else Root's HEAD.
fn target(ctx: &Ctx) -> anyhow::Result<Target> {
    let head = ctx.located.repo.head_commit()?;
    let branch = integrate::target_branch(ctx, None).unwrap_or_else(|_| "HEAD".to_owned());
    let head = integrate::branch_head(ctx, &branch).unwrap_or(head);
    Ok(Target { branch, head })
}

/// The grafts to forecast, in landing order: the live ones by name, or the
/// ones named, in the order given.
fn choose(ctx: &Ctx, names: &[String]) -> anyhow::Result<Vec<GraftRecord>> {
    if names.is_empty() {
        let mut live: Vec<GraftRecord> = ctx
            .located
            .store
            .grafts()?
            .into_iter()
            .filter(|g| g.state == GraftState::Live && !g.is_ref())
            .collect();
        live.sort_by_key(|g| g.name.to_string());
        return Ok(live);
    }
    let mut seen = BTreeSet::new();
    let mut chosen = Vec::new();
    for given in names {
        let name = parse_name(given)?;
        if !seen.insert(name.to_string()) {
            continue;
        }
        let record = find(&ctx.located.store, &name)?;
        if record.state != GraftState::Live {
            bail!(
                "graft {name} is {}; only live grafts can be forecast",
                record.state
            );
        }
        chosen.push(record);
    }
    Ok(chosen)
}

/// Those of `records` whose changes can be read, with their changes.
fn candidates(
    ctx: &Ctx,
    records: Vec<GraftRecord>,
    head: &CommitId,
    out: &mut Output,
) -> Vec<Candidate> {
    let mut chosen = Vec::new();
    for record in records {
        match integrate::changes(ctx, &record, out) {
            Ok(files) => chosen.push(Candidate {
                graft: record.name.to_string(),
                at_target: record.base_commit == *head,
                files,
            }),
            Err(e) => out.warnings.push(format!(
                "graft {}: cannot read its changes ({e:#})",
                record.name
            )),
        }
    }
    chosen
}

/// `path` in the target's tree, or `None` where it is not a file there.
fn trunk_version(repo: &Repo, head: &CommitId, path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    match repo.read_file_at(head, path) {
        Ok(version) => Ok(version),
        Err(_) if repo.tree_has(head, path)? => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A scratch directory for the merge tools, removed when dropped. It lives
/// under the Root's home, like radar's checkouts, never in a graft.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(ctx: &Ctx) -> anyhow::Result<Self> {
        let parent = ctx.root_dir().join("forecast");
        let dir = parent.join(GraftId::random()?.to_string());
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self { dir })
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        if let Some(parent) = self.dir.parent() {
            // Only succeeds while empty, which is the point.
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// Merges one graft's version of a file onto `ours` (the target's, or
/// another graft's), as `graft integrate` would. Symlinks are not merged:
/// one side must have left them alone.
fn land(
    merger: &Merger,
    scratch: &Path,
    d: &FileDiff,
    ours: Option<&[u8]>,
) -> Result<Merged, graft_integrate::MergeError> {
    if d.mode == SYMLINK || d.old_mode == Some(SYMLINK) {
        return Ok(if ours == d.new.as_deref() || ours == d.old.as_deref() {
            Merged::Clean {
                contents: d.new.clone(),
                method: Method::Taken,
            }
        } else {
            Merged::Conflict {
                markers: None,
                reason: "a symlink changed on both sides, and symlinks are not merged".to_owned(),
            }
        });
    }
    merger.merge(
        &d.change.path,
        d.old.as_deref(),
        ours,
        d.new.as_deref(),
        scratch,
    )
}

/// `Merger`'s reason, told for the two sides this pair names.
fn detail(reason: &str, ours: &str, theirs: &str) -> String {
    reason.replace("Root", ours).replace("the graft", theirs)
}

/// Replays `candidates` in order, each onto the tree the previous ones
/// left, and reports every file two of them (or Root and one of them)
/// would have to resolve by hand. Rows name the pair and the path.
fn simulate(
    candidates: &[Candidate],
    merger: &Merger,
    label: &str,
    trunk: &dyn Fn(&Path) -> anyhow::Result<Option<Vec<u8>>>,
    scratch: &Path,
) -> anyhow::Result<(Vec<Row>, Vec<String>)> {
    let mut versions = Versions::new();
    // What a conflict is blamed on, one graft at a time.
    let mut written = Written::new();
    let mut rows = BTreeSet::new();
    let mut notes = BTreeSet::new();
    let mut row = |grafts: [String; 2], path: &Path, reason: &str| {
        rows.insert(Row {
            level: Level::Conflict,
            grafts: grafts.clone(),
            path: Some(path.to_path_buf()),
            symbols: Vec::new(),
            detail: detail(reason, &grafts[0], &grafts[1]),
            hunks: None,
        });
    };
    for candidate in candidates {
        for d in &candidate.files {
            let path = &d.change.path;
            let ours = if let Some(ours) = versions.get(path) {
                ours.clone()
            } else {
                let ours = if candidate.at_target {
                    d.old.clone()
                } else {
                    trunk(path)?
                };
                versions.insert(path.clone(), ours.clone());
                ours
            };
            let outcome = match land(merger, scratch, d, ours.as_deref()) {
                Ok(outcome) => outcome,
                Err(e) => {
                    notes.insert(format!(
                        "{}: cannot merge {} ({e})",
                        candidate.graft,
                        path.display()
                    ));
                    continue;
                }
            };
            let reason = match outcome {
                Merged::Clean { contents, .. } => {
                    versions.insert(path.clone(), contents);
                    if d.new != d.old {
                        written
                            .entry(path.clone())
                            .or_default()
                            .push((candidate.graft.clone(), d.new.clone()));
                    }
                    continue;
                }
                Merged::Kept { contents, side } => {
                    versions.insert(path.clone(), Some(contents));
                    notes.insert(format!(
                        "{}: {}; {}",
                        candidate.graft,
                        detail(side.describe(), label, &candidate.graft),
                        match side {
                            graft_integrate::DeletedIn::Graft => "the deletion would not land",
                            graft_integrate::DeletedIn::Root => "the file would come back",
                        }
                    ));
                    continue;
                }
                Merged::Conflict { reason, .. } => reason,
            };
            // Blame the graft whose own version of the file collides with
            // this one, not merely whichever wrote last: the merge it fails
            // against may be the earlier change still in the file. One
            // earlier graft needs no check; several are tried until one
            // collides.
            let before = written.get(path).cloned().unwrap_or_default();
            let mut blamed = match before.as_slice() {
                [] => None,
                // The tree holds exactly what the last writer left there.
                [(graft, _)] => Some(graft.clone()),
                [.., (graft, version)] if ours.as_ref() == version.as_ref() => Some(graft.clone()),
                _ => before
                    .iter()
                    .find(|(_, version)| {
                        matches!(
                            land(merger, scratch, d, version.as_deref()),
                            Ok(Merged::Conflict { .. })
                        )
                    })
                    .map(|(graft, _)| graft.clone()),
            };
            if blamed.is_none() {
                blamed = before.last().map(|(graft, _)| graft.clone());
            }
            let writer = blamed.unwrap_or_else(|| label.to_owned());
            row([writer, candidate.graft.clone()], path, &reason);
        }
    }
    Ok((rows.into_iter().collect(), notes.into_iter().collect()))
}

/// `graft radar --forecast [NAMES]...`: what integrating `names` (default:
/// every live graft) would conflict on, in the order given.
pub(crate) fn run(
    ctx: &mut Ctx,
    names: &[String],
    json: bool,
    out: &mut Output,
) -> anyhow::Result<()> {
    let target = target(ctx)?;
    let records = choose(ctx, names)?;
    if records.is_empty() {
        bail!("no live grafts to forecast");
    }
    let candidates = candidates(ctx, records, &target.head, out);
    if candidates.is_empty() {
        bail!("none of these grafts has any changes to forecast");
    }
    let scratch = Scratch::new(ctx)?;
    let trunk = |path: &Path| trunk_version(&ctx.located.repo, &target.head, path);
    let (rows, notes) = simulate(
        &candidates,
        &Merger::detect(),
        &format!("Root ({})", target.branch),
        &trunk,
        scratch.path(),
    )?;
    let order: Vec<String> = candidates.iter().map(|c| c.graft.clone()).collect();
    let onto = format!("Root's {} ({})", target.branch, target.head.short(7));
    // A forecast replays this Root's grafts only, so a Root elsewhere holding
    // grafts of the same repository is outside even its narrow promise.
    let second = super::radar::unsearched_roots(ctx)?;
    let warning =
        (!second.is_empty()).then(|| super::radar::unsearched_warning(&second, "radar --forecast"));
    if json {
        out.json = Some(serde_json::json!({
            "target": {"branch": target.branch, "commit": target.head.to_string()},
            "order": order,
            "conflicts": rows.len(),
            "overlaps": rows,
            "notes": notes,
            "second_roots": crate::root::second_roots_json(&second),
        }));
        return Ok(());
    }
    let mut text = String::new();
    if let Some(warning) = &warning {
        let _ = writeln!(text, "warning: {warning}");
    }
    let _ = writeln!(text, "forecast: {} onto {onto}", order.join(", "));
    if rows.is_empty() {
        text.push_str("No conflicts among these grafts: each merges cleanly in this order.\n");
    } else {
        let _ = writeln!(
            text,
            "{:<10} {:<30} {:<30} DETAIL",
            "LEVEL", "GRAFTS", "PATH"
        );
        for row in &rows {
            text.push_str(&row_text(row));
            text.push('\n');
        }
    }
    for note in &notes {
        let _ = writeln!(text, "note: {note}");
    }
    out.stdout = text;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use graft_root::graft::{Change, ChangeKind};

    const BASE: &str = "one\ntwo\nthree\nfour\nfive\n";

    fn edit(path: &str, kind: ChangeKind, old: Option<&str>, new: Option<&str>) -> FileDiff {
        FileDiff {
            change: Change {
                path: path.into(),
                kind,
            },
            mode: 0o100_644,
            old_mode: old.map(|_| 0o100_644),
            old: old.map(|s| s.as_bytes().to_vec()),
            new: new.map(|s| s.as_bytes().to_vec()),
        }
    }

    fn modified(path: &str, new: &str) -> FileDiff {
        edit(path, ChangeKind::Modified, Some(BASE), Some(new))
    }

    fn candidate(graft: &str, files: Vec<FileDiff>) -> Candidate {
        Candidate {
            graft: graft.into(),
            at_target: true,
            files,
        }
    }

    fn forecast(candidates: &[Candidate]) -> (Vec<Row>, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let none = |_: &Path| Ok(None);
        simulate(
            candidates,
            &Merger::line_only(),
            "Root (main)",
            &none,
            dir.path(),
        )
        .unwrap()
    }

    fn summary(rows: &[Row]) -> Vec<(String, String, String)> {
        rows.iter()
            .map(|r| {
                (
                    r.grafts.join("+"),
                    r.path.as_ref().unwrap().display().to_string(),
                    r.detail.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn disjoint_changes_do_not_conflict() {
        let (rows, notes) = forecast(&[
            candidate("a", vec![modified("lib", "ONE\ntwo\nthree\nfour\nfive\n")]),
            candidate("b", vec![modified("lib", "one\ntwo\nthree\nfour\nFIVE\n")]),
            candidate("c", vec![edit("new", ChangeKind::Added, None, Some("x"))]),
        ]);
        assert!(rows.is_empty(), "{rows:?}");
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn the_same_lines_conflict_and_name_the_pair() {
        let (rows, notes) = forecast(&[
            candidate("a", vec![modified("lib", "ONE\ntwo\nthree\nfour\nfive\n")]),
            candidate("b", vec![modified("lib", "UNO\ntwo\nthree\nfour\nfive\n")]),
            candidate(
                "c",
                vec![modified("other", "ONE\ntwo\nthree\nfour\nfive\n")],
            ),
        ]);
        assert!(notes.is_empty(), "{notes:?}");
        let found = summary(&rows);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "a+b");
        assert_eq!(found[0].1, "lib");
        assert_eq!(rows[0].level, Level::Conflict);
    }

    #[test]
    fn each_side_is_merged_onto_what_the_last_one_left() {
        // a edits line 1, b edits line 5 (clean), c edits line 1 again
        // against the base, so c collides with a, not with b.
        let (rows, _) = forecast(&[
            candidate("a", vec![modified("lib", "ONE\ntwo\nthree\nfour\nfive\n")]),
            candidate("b", vec![modified("lib", "one\ntwo\nthree\nfour\nFIVE\n")]),
            candidate("c", vec![modified("lib", "UNO\ntwo\nthree\nfour\nfive\n")]),
        ]);
        assert_eq!(summary(&rows)[0].0, "a+c");
    }

    #[test]
    fn deleting_what_another_changed_is_a_note_not_a_conflict() {
        let (rows, notes) = forecast(&[
            candidate(
                "a",
                vec![edit("lib", ChangeKind::Deleted, Some(BASE), None)],
            ),
            candidate("b", vec![modified("lib", "ONE\ntwo\nthree\nfour\nfive\n")]),
        ]);
        assert!(summary(&rows).is_empty(), "{rows:?}");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("b: deleted in Root (main), changed in b")
                && notes[0].contains("the file would come back"),
            "{notes:?}"
        );
    }

    #[test]
    fn a_symlink_changed_twice_is_not_merged() {
        let mut link = edit("link", ChangeKind::Modified, Some("one"), Some("two"));
        link.mode = SYMLINK;
        link.old_mode = Some(SYMLINK);
        let mut other = edit("link", ChangeKind::Modified, Some("one"), Some("three"));
        other.mode = SYMLINK;
        other.old_mode = Some(SYMLINK);
        let (rows, _) = forecast(&[candidate("a", vec![link]), candidate("b", vec![other])]);
        assert!(
            summary(&rows)[0].2.contains("symlink"),
            "{:?}",
            summary(&rows)
        );
    }

    #[test]
    fn a_graft_with_no_changes_is_skipped() {
        let (rows, notes) = forecast(&[candidate("a", Vec::new())]);
        assert!(rows.is_empty() && notes.is_empty());
    }

    #[test]
    fn conflicts_with_the_target_name_root() {
        let dir = tempfile::tempdir().unwrap();
        let moved = |_: &Path| Ok(Some(b"ROOT\ntwo\nthree\nfour\nfive\n".to_vec()));
        let graft = Candidate {
            graft: "a".into(),
            at_target: false,
            files: vec![modified("lib", "ONE\ntwo\nthree\nfour\nfive\n")],
        };
        let (rows, _) = simulate(
            &[graft],
            &Merger::line_only(),
            "Root (main)",
            &moved,
            dir.path(),
        )
        .unwrap();
        let found = summary(&rows);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "Root (main)+a");
        assert!(!found[0].2.is_empty(), "{found:?}");
    }
}
