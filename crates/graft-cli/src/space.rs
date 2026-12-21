//! `graft doctor`'s space accounting (ADR 0085): what each Root and its
//! grafts occupy, graft by graft, and which of those bytes pruning one would
//! actually free.
//!
//! The distinction is the whole point: a graft's files are reflinks of
//! Root's, and its dependency layers are reflinks of the layer cache, so
//! deleting a graft frees only the blocks nobody else holds. `tree_usage`
//! measures exactly that split per graft, and Root's own working tree and
//! `.git` are reported apart from it so nothing is counted twice.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use graft_fs::human_bytes;

/// One graft's disk use.
#[derive(Debug, Clone)]
pub(crate) struct GraftSpace {
    /// The graft's name.
    pub name: String,
    /// Its recorded state (`live`, `integrated`, `created`).
    pub state: String,
    /// Its backend, when the Root's schema records one.
    pub backend: Option<String>,
    /// Where its working tree is.
    pub path: PathBuf,
    /// Allocated bytes of its working tree; `None` when unmeasured.
    pub on_disk: Option<u64>,
    /// Of those, the bytes no other file shares: what pruning frees.
    pub freed: Option<u64>,
    /// Of those, the bytes shared with Root's working tree or the layer
    /// cache, which pruning does not free.
    pub shared: Option<u64>,
    /// The newest write in its working tree, in milliseconds since the Unix
    /// epoch.
    pub newest_write: Option<i64>,
    /// Why it could not be measured, when it could not.
    pub note: Option<String>,
}

/// One Root's disk use.
#[derive(Debug, Clone, Default)]
pub(crate) struct RootSpace {
    /// The Root's working tree, when its recorded path still exists.
    pub worktree: Option<u64>,
    /// The Root's `.git`, when it is a directory here (not a linked
    /// worktree's pointer file).
    pub git_dir: Option<u64>,
    /// `$GRAFT_HOME/roots/<id>/graft.db` and its write-ahead log.
    pub database: u64,
    /// Delta blobs of virtual grafts.
    pub blobs: u64,
    /// The layer cache: dependency trees every graft reflinks.
    pub layers: u64,
    /// Everything else under the Root's directory: logs, reports, pins.
    pub other: u64,
    /// Every graft of the Root, largest first.
    pub grafts: Vec<GraftSpace>,
    /// Why part of the Root could not be measured, when it could not.
    pub note: Option<String>,
}

impl RootSpace {
    /// Graft's own data for this Root: the layer cache, delta blobs and
    /// metadata. Layers are shared by every graft, so this is reported apart
    /// from the grafts' working trees.
    pub(crate) fn graft_data(&self) -> u64 {
        self.database
            .saturating_add(self.blobs)
            .saturating_add(self.layers)
            .saturating_add(self.other)
    }

    /// Allocated bytes of every measured graft's working tree.
    pub(crate) fn grafts_on_disk(&self) -> Option<u64> {
        let mut total = 0;
        let mut any = false;
        for g in &self.grafts {
            if let Some(bytes) = g.on_disk {
                total += bytes;
                any = true;
            }
        }
        any.then_some(total)
    }

    /// Bytes pruning every graft of this Root would free.
    pub(crate) fn freed_by_prune(&self) -> Option<u64> {
        let mut total = 0;
        let mut any = false;
        for g in &self.grafts {
            if let Some(bytes) = g.freed {
                total += bytes;
                any = true;
            }
        }
        any.then_some(total)
    }

    /// Bytes of the grafts' working trees that pruning would leave behind,
    /// because Root or the layer cache holds the same blocks.
    pub(crate) fn shared(&self) -> Option<u64> {
        Some(self.grafts_on_disk()? - self.freed_by_prune()?)
    }

    /// Everything the Root and its grafts occupy.
    pub(crate) fn total(&self) -> u64 {
        self.worktree
            .unwrap_or(0)
            .saturating_add(self.git_dir.unwrap_or(0))
            .saturating_add(self.graft_data())
            .saturating_add(self.grafts_on_disk().unwrap_or(0))
    }

    /// The grafts whose measurement failed, so their bytes are unknown.
    fn unmeasured(&self) -> usize {
        self.grafts.iter().filter(|g| g.on_disk.is_none()).count()
    }
}

/// Allocated bytes of `path` and everything under it, shared blocks
/// included; `None` when it cannot be read.
fn bytes(path: &Path) -> Option<u64> {
    graft_fs::tree_usage(path).ok().map(|u| u.allocated)
}

/// One graft's working tree, measured once: what it holds, how much of that
/// pruning frees, and how much stays because Root or the layer cache holds
/// the same blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usage {
    /// Allocated bytes of the tree.
    pub on_disk: u64,
    /// Of those, the bytes no other file shares: what pruning frees.
    pub freed: u64,
    /// Of those, the bytes shared with Root's working tree or the layer
    /// cache, which pruning does not free.
    pub shared: u64,
    /// The newest write the walk saw, in milliseconds since the Unix epoch.
    pub newest_write: Option<i64>,
}

impl Usage {
    /// One measurement split into what pruning frees and what it does not.
    /// This is the only place freed bytes are computed, so `graft doctor`
    /// and `graft prune --dry-run` cannot disagree about what pruning costs
    /// a person their disk.
    fn of(usage: &graft_fs::TreeUsage) -> Self {
        Self {
            on_disk: usage.allocated,
            freed: usage.unshared,
            shared: usage.allocated.saturating_sub(usage.unshared),
            newest_write: usage.newest_write,
        }
    }
}

/// Walks a graft's working tree once and splits it (ADR 0085). `graft
/// doctor` and `graft prune --dry-run` both measure through here.
pub(crate) fn usage(path: &Path) -> Result<Usage, String> {
    graft_fs::tree_usage(path)
        .map(|u| Usage::of(&u))
        .map_err(|e| format!("cannot measure {}: {e}", path.display()))
}

/// Measures one Root's directory and every graft it records.
pub(crate) fn measure(root: &graft_store::RootSchema) -> RootSpace {
    let mut space = RootSpace::default();
    let dir = &root.dir;
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let path = entry.path();
                match name.as_ref() {
                    // Measured per graft below, so each one gets its own
                    // numbers.
                    "mounts" => {}
                    "blobs" => space.blobs = bytes(&path).unwrap_or(0),
                    "layers" => space.layers = bytes(&path).unwrap_or(0),
                    _ => {
                        let measured = bytes(&path).unwrap_or(0);
                        if name.starts_with("graft.db") {
                            space.database += measured;
                        } else {
                            space.other += measured;
                        }
                    }
                }
            }
        }
        Err(e) => space.note = Some(format!("cannot read {}: {e}", dir.display())),
    }

    if let Some(tree) = root.path.as_ref().filter(|p| p.is_dir()) {
        space.worktree = bytes(tree);
        if let Some(git) = tree.join(".git").is_dir().then(|| tree.join(".git")) {
            let git_bytes = bytes(&git).unwrap_or(0);
            space.git_dir = Some(git_bytes);
            space.worktree = space.worktree.map(|w| w.saturating_sub(git_bytes));
        }
    }

    let grafts = match graft_store::inspect_grafts(dir) {
        Ok(grafts) => grafts,
        Err(e) => {
            space.note = Some(match space.note {
                Some(note) => format!("{note}; {e}"),
                None => e,
            });
            Vec::new()
        }
    };
    for g in grafts {
        space.grafts.push(graft_space(dir, &g));
    }
    space.grafts.sort_by(|a, b| {
        b.on_disk
            .unwrap_or(0)
            .cmp(&a.on_disk.unwrap_or(0))
            .then_with(|| a.name.cmp(&b.name))
    });
    space
}

/// One graft's numbers, from one walk of its mount.
fn graft_space(dir: &Path, g: &graft_store::GraftSummary) -> GraftSpace {
    let path = dir.join("mounts").join(&g.name);
    let mut space = GraftSpace {
        name: g.name.clone(),
        state: g.state.clone(),
        backend: g.backend.clone(),
        path: path.clone(),
        on_disk: None,
        freed: None,
        shared: None,
        newest_write: None,
        note: None,
    };
    if matches!(g.backend.as_deref(), Some("fuse" | "nfs")) {
        // A virtual graft's files are served, not stored: its writes are
        // delta blobs, counted in the Root's graft data.
        space.note = Some(format!(
            "{} graft, not walked",
            g.backend.as_deref().unwrap_or("virtual")
        ));
        return space;
    }
    match usage(&path) {
        Ok(measured) => {
            space.on_disk = Some(measured.on_disk);
            space.freed = Some(measured.freed);
            space.shared = Some(measured.shared);
            space.newest_write = measured.newest_write;
        }
        Err(note) => space.note = Some(note),
    }
    space
}

/// Doctor's lines for one Root, and the same numbers as JSON.
pub(crate) struct Rendered {
    /// Lines to add to doctor's text.
    pub text: String,
    /// The JSON object for this Root.
    pub json: serde_json::Value,
}

/// How many grafts doctor names per Root before summarising the rest.
const NAMED: usize = 10;

/// `3d ago`, `2h ago`, `just now`.
fn ago(then: i64, now: i64) -> String {
    let secs = (now - then).max(0) / 1000;
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        86_400..2_592_000 => format!("{}d ago", secs / 86_400),
        2_592_000..31_536_000 => format!("{}w ago", secs / 604_800),
        _ => format!("{}y ago", secs / 31_536_000),
    }
}

/// Renders one Root's accounting, once per Root under `$GRAFT_HOME`.
pub(crate) fn render(root: &graft_store::RootSchema, space: &RootSpace, now: i64) -> Rendered {
    let mut text = String::new();
    let name = root.path.as_ref().map_or_else(
        || root.dir.display().to_string(),
        |p| p.display().to_string(),
    );
    text.push_str(&summary(&name, space));
    text.push_str(&graft_lines(space, now));
    if let Some(note) = &space.note {
        let _ = writeln!(text, "                {note}");
    }
    let json = serde_json::json!({
        "path": root.path.as_ref().map(|p| p.display().to_string()),
        "id": root.id.map(|id| id.to_string()),
        "directory": root.dir.display().to_string(),
        "total_bytes": space.total(),
        "worktree_bytes": space.worktree,
        "git_dir_bytes": space.git_dir,
        "graft_data_bytes": space.graft_data(),
        "graft_data_parts": {
            "database": space.database,
            "delta_blobs": space.blobs,
            "layers": space.layers,
            "logs_and_other": space.other,
        },
        "grafts_on_disk_bytes": space.grafts_on_disk(),
        "freed_by_prune_bytes": space.freed_by_prune(),
        "shared_bytes": space.shared(),
        "unmeasured_grafts": space.unmeasured(),
        "grafts": space.grafts.iter().map(|g| serde_json::json!({
            "name": g.name,
            "state": g.state,
            "backend": g.backend,
            "path": g.path.display().to_string(),
            "on_disk_bytes": g.on_disk,
            "freed_by_prune_bytes": g.freed,
            "shared_bytes": g.shared,
            "newest_write_at": g.newest_write.map(graft_core::Timestamp::from_millis).map(|t| t.to_string()),
            "note": g.note,
        })).collect::<Vec<_>>(),
    });
    Rendered { text, json }
}

/// One Root's totals and where they come from.
fn summary(name: &str, space: &RootSpace) -> String {
    use std::fmt::Write as _;

    let mut text = String::new();
    let mut total = format!("{} in all", human_bytes(space.total()));
    if space.grafts.len() > 1 {
        let _ = write!(total, ", {} grafts", space.grafts.len());
    }
    let _ = writeln!(text, "{:<14}{name}: {total}", "space");
    let mut parts = Vec::new();
    if let Some(tree) = space.worktree {
        parts.push(format!("root tree {}", human_bytes(tree)));
    }
    if let Some(git) = space.git_dir {
        parts.push(format!("root .git {}", human_bytes(git)));
    }
    if space.graft_data() > 0 {
        let mut data = vec![format!("database {}", human_bytes(space.database))];
        if space.blobs > 0 {
            data.push(format!("delta blobs {}", human_bytes(space.blobs)));
        }
        if space.layers > 0 {
            data.push(format!("layers {}", human_bytes(space.layers)));
        }
        if space.other > 0 {
            data.push(format!("logs and other {}", human_bytes(space.other)));
        }
        parts.push(format!(
            "graft data {} ({})",
            human_bytes(space.graft_data()),
            data.join(", ")
        ));
    }
    if !parts.is_empty() {
        let _ = writeln!(text, "              {}", parts.join(" + "));
    }
    if space.worktree.is_some() || space.git_dir.is_some() {
        let _ = writeln!(
            text,
            "              root tree and .git are Root's own: a graft copies or reflinks them, \
             and pruning a graft frees none of these bytes"
        );
    }
    text
}

/// The graft total and every graft under it, largest first.
fn graft_lines(space: &RootSpace, now: i64) -> String {
    use std::fmt::Write as _;

    let mut text = String::new();
    let _ = match (space.grafts_on_disk(), space.freed_by_prune()) {
        (Some(on_disk), Some(freed)) => writeln!(
            text,
            "{:<14}{} on disk in {} graft(s); pruning them all frees {}, the rest ({}) is shared \
             with Root and the layer cache",
            "  grafts",
            human_bytes(on_disk),
            space.grafts.len(),
            human_bytes(freed),
            human_bytes(on_disk - freed),
        ),
        (Some(on_disk), None) => writeln!(
            text,
            "{:<14}{} on disk in {} graft(s); none of it could be split into shared and \
             unshared bytes, so pruning's gain is unknown",
            "  grafts",
            human_bytes(on_disk),
            space.grafts.len(),
        ),
        _ => writeln!(
            text,
            "{:<14}no graft's working tree could be measured",
            "  grafts"
        ),
    };
    for g in space.grafts.iter().take(NAMED) {
        let _ = writeln!(text, "                {}", graft_line(g, now));
    }
    if space.grafts.len() > NAMED {
        let rest = &space.grafts[NAMED..];
        let rest_bytes: u64 = rest.iter().filter_map(|g| g.on_disk).sum();
        let _ = writeln!(
            text,
            "                and {} more ({})",
            rest.len(),
            human_bytes(rest_bytes)
        );
    }
    text
}

/// One graft: what it holds, what pruning frees, when it was last written.
fn graft_line(g: &GraftSpace, now: i64) -> String {
    let freed = g.freed.map_or_else(
        || g.note.clone().unwrap_or_else(|| "unknown".to_owned()),
        |freed| {
            let shared = g.shared.map_or_else(String::new, |shared| {
                if shared > 0 {
                    format!(", {} shared with Root and layers", human_bytes(shared))
                } else {
                    String::new()
                }
            });
            format!("pruning frees {}{shared}", human_bytes(freed))
        },
    );
    let when = g.newest_write.map_or_else(
        || "last write unknown".to_owned(),
        |at| format!("last written {}", ago(at, now)),
    );
    let backend = g
        .backend
        .as_deref()
        .filter(|b| *b != "reflink")
        .map_or_else(String::new, |b| format!(" {b}"));
    format!(
        "{}  {}{backend}: {} on disk, {freed}; {when}",
        g.name,
        g.state,
        g.on_disk
            .map_or_else(|| "unmeasured".to_owned(), human_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graft(name: &str, on_disk: u64, freed: u64) -> GraftSpace {
        GraftSpace {
            name: name.to_owned(),
            state: "live".to_owned(),
            backend: Some("reflink".to_owned()),
            path: PathBuf::from("/nowhere"),
            on_disk: Some(on_disk),
            freed: Some(freed),
            shared: Some(on_disk - freed),
            newest_write: Some(1_700_000_000_000),
            note: None,
        }
    }

    fn root() -> graft_store::RootSchema {
        graft_store::RootSchema {
            dir: PathBuf::from("/home/.graft/roots/abc"),
            id: None,
            path: Some(PathBuf::from("/code/cal")),
            found: Some(graft_store::SCHEMA_VERSION),
            writer: None,
            error: None,
        }
    }

    #[test]
    fn pruning_frees_only_the_unshared_bytes() {
        let space = RootSpace {
            worktree: Some(18_000),
            git_dir: Some(1_000),
            database: 10,
            layers: 400,
            grafts: vec![graft("try-calendar", 26_000, 25_900)],
            ..RootSpace::default()
        };
        assert_eq!(space.grafts_on_disk(), Some(26_000));
        assert_eq!(space.freed_by_prune(), Some(25_900));
        assert_eq!(space.shared(), Some(100));
        assert_eq!(space.graft_data(), 410);
        // Root tree + .git + graft data + graft tree, counted once each.
        assert_eq!(space.total(), 18_000 + 1_000 + 410 + 26_000);
        let rendered = render(&root(), &space, 1_700_086_400_000);
        assert!(rendered.text.contains("try-calendar"), "{}", rendered.text);
        assert!(
            rendered.text.contains("pruning frees 25.3 KiB"),
            "{}",
            rendered.text
        );
        assert!(
            rendered
                .text
                .contains("shared with Root and the layer cache"),
            "{}",
            rendered.text
        );
        assert_eq!(rendered.json["freed_by_prune_bytes"], 25_900);
        assert_eq!(rendered.json["shared_bytes"], 100);
        assert_eq!(rendered.json["grafts"][0]["name"], "try-calendar");
    }

    #[test]
    fn a_graft_that_shares_everything_frees_nothing() {
        let space = RootSpace {
            grafts: vec![graft("untouched", 26_000, 0)],
            ..RootSpace::default()
        };
        assert_eq!(space.shared(), Some(26_000));
        let rendered = render(&root(), &space, 1_700_086_400_000);
        assert!(
            rendered.text.contains("pruning frees 0 B"),
            "{}",
            rendered.text
        );
        assert!(
            rendered
                .text
                .contains("25.4 KiB shared with Root and layers"),
            "{}",
            rendered.text
        );
    }

    #[test]
    fn unmeasured_grafts_are_not_counted_as_free() {
        let space = RootSpace {
            grafts: vec![
                graft("a", 1_000, 400),
                GraftSpace {
                    name: "b".to_owned(),
                    state: "live".to_owned(),
                    backend: Some("fuse".to_owned()),
                    path: PathBuf::from("/nowhere/b"),
                    on_disk: None,
                    freed: None,
                    shared: None,
                    newest_write: None,
                    note: Some("fuse graft, not walked".to_owned()),
                },
            ],
            ..RootSpace::default()
        };
        assert_eq!(space.grafts_on_disk(), Some(1_000));
        assert_eq!(space.freed_by_prune(), Some(400));
        assert_eq!(space.shared(), Some(600));
        assert_eq!(space.unmeasured(), 1);
        let rendered = render(&root(), &space, 1_700_086_400_000);
        assert_eq!(rendered.json["unmeasured_grafts"], 1);
    }

    #[test]
    fn ages_are_coarse() {
        let now = 1_700_000_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now - 5 * 60_000, now), "5m ago");
        assert_eq!(ago(now - 3 * 3_600_000, now), "3h ago");
        assert_eq!(ago(now - 2 * 86_400_000, now), "2d ago");
        assert_eq!(ago(now - 21 * 86_400_000, now), "21d ago");
        assert_eq!(ago(now - 70 * 86_400_000, now), "10w ago");
        // A clock that ran backwards still reads as recent, never negative.
        assert_eq!(ago(now + 60_000, now), "just now");
    }
}
