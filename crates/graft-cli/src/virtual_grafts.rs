//! Status, diff, disk use and prune safety for virtual (FUSE) grafts, from
//! their delta (ADR 0008).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use graft_root::graft::{ChangeKind, FileDiff, GraftRepo};
use graft_root::tree::ObjectStore;
use graft_store::GraftRecord;
use graft_store::blobs::BlobStore;
use graft_store::registry::Located;

/// What graft `record` changed against its base, with contents, hiding
/// added paths its ignore rules exclude, as git status does. The ignore
/// rules are read through the mount at `mount`; if it cannot be read, the
/// unfiltered changes are returned with a warning.
/// Asks graftd to journal the graft's pending writes (NFS grafts journal a
/// file only once it goes idle), so the delta read next is current.
pub(crate) fn sync(
    home: &graft_core::GraftHome,
    located: &Located,
    record: &GraftRecord,
    warnings: &mut Vec<String>,
) {
    let Ok(mut client) = graft_daemon::Client::connect(home) else {
        return;
    };
    if let Err(e) = client.sync(&located.record.id, &record.name) {
        warnings.push(format!(
            "graft {}: recent writes may be missing ({e})",
            record.name
        ));
    }
}

/// As [`diffs`], with the graft's delta laid over `since` instead of its base
/// commit: what `graft diff --against <ref>` shows (ADR 0081).
pub(crate) fn diffs_since_commit(
    home: &graft_core::GraftHome,
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
    since: &graft_core::CommitId,
    warnings: &mut Vec<String>,
) -> anyhow::Result<Vec<FileDiff>> {
    diffs_since(
        home,
        located,
        root_dir,
        mount,
        record,
        Read {
            since,
            settle: false,
        },
        warnings,
    )
}

pub(crate) fn diffs(
    home: &graft_core::GraftHome,
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
    warnings: &mut Vec<String>,
) -> anyhow::Result<Vec<FileDiff>> {
    diffs_since(
        home,
        located,
        root_dir,
        mount,
        record,
        Read {
            since: &record.base_commit,
            settle: false,
        },
        warnings,
    )
}

/// As [`diffs`], for a change set that must be whole: a landing, or a prune
/// deciding whether work would be lost (ADR 0068). A write the client has
/// not flushed yet is in the mount and not in the delta, so the client is
/// made to flush first; a graft whose mount cannot be made to settle is an
/// error rather than an incomplete change set.
///
/// # Errors
///
/// As for [`diffs`], plus a failure to settle the mount.
pub(crate) fn diffs_settled(
    home: &graft_core::GraftHome,
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
    warnings: &mut Vec<String>,
) -> anyhow::Result<Vec<FileDiff>> {
    diffs_since(
        home,
        located,
        root_dir,
        mount,
        record,
        Read {
            since: &record.base_commit,
            settle: true,
        },
        warnings,
    )
}

/// What graft `record` holds beyond the tree of `since`, the graft's delta
/// laid over that commit instead of its base. For a landed graft `since` is
/// the commit it landed, so what landed is not counted as work pruning
/// would lose.
/// How a graft's changes are read.
#[derive(Clone, Copy)]
struct Read<'a> {
    /// The commit the delta is laid over.
    since: &'a graft_core::CommitId,
    /// Make the mount settle before the delta is read: for a change set that
    /// must be whole (a landing, a prune's safety check, ADR 0068).
    settle: bool,
}

fn diffs_since(
    home: &graft_core::GraftHome,
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
    read: Read<'_>,
    warnings: &mut Vec<String>,
) -> anyhow::Result<Vec<FileDiff>> {
    if read.settle {
        // Before the daemon sync, so the order is: the client writes back,
        // graftd journals what it holds, the delta is read.
        graft_fs::settle_client_writes(record.backend).with_context(|| {
            format!(
                "flushing {}'s mount before reading its changes",
                record.name
            )
        })?;
    }
    sync(home, located, record, warnings);
    let since = read.since;
    let objects = ObjectStore::open(&located.repo);
    let layers = graft_fs::layer_mounts(&located.store, root_dir, record.id)?;
    let delta = located.store.delta(record.id)?;
    let blobs = BlobStore::new(root_dir.join("blobs"));
    let diffs = graft_fs::virtual_diffs(&objects, since, layers, &delta, &blobs)?;
    let added: Vec<PathBuf> = diffs
        .iter()
        .filter(|d| d.change.kind == ChangeKind::Added)
        .map(|d| d.change.path.clone())
        .collect();
    if added.is_empty() {
        return Ok(diffs);
    }
    match GraftRepo::open(mount).and_then(|g| g.ignored(&added)) {
        Ok(ignored) => Ok(graft_fs::without_ignored(diffs, &ignored)),
        Err(e) => {
            warnings.push(format!(
                "cannot read graft {}'s ignore rules ({e}); ignored files are listed too",
                record.name
            ));
            Ok(diffs)
        }
    }
}

/// Bytes the graft stores of its own.
pub(crate) fn disk(
    located: &Located,
    root_dir: &Path,
    record: &GraftRecord,
) -> anyhow::Result<u64> {
    Ok(graft_fs::virtual_disk_usage(
        &located.store,
        root_dir,
        record.id,
    )?)
}

/// Why pruning would lose work, if it would: what the graft holds beyond
/// `since` (its base, or the commit a landed graft landed), or commits in
/// the graft's `.git` that Root does not have.
pub(crate) fn work_at_risk(
    home: &graft_core::GraftHome,
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
    since: &graft_core::CommitId,
    settle: bool,
) -> anyhow::Result<Option<crate::grafts::Risk>> {
    let mut risk = crate::grafts::Risk::default();
    let mut warnings = Vec::new();
    let changes = diffs_since(
        home,
        located,
        root_dir,
        mount,
        record,
        Read { since, settle },
        &mut warnings,
    )?;
    if !changes.is_empty() {
        let shown: Vec<_> = changes
            .iter()
            .take(5)
            .map(|d| d.change.path.display().to_string())
            .collect();
        let what = if since == &record.base_commit {
            "changes since base".to_owned()
        } else {
            format!("changes since it landed at {}", since.short(7))
        };
        let _ = write!(risk.text, "  {what}: {}", shown.join(", "));
        if changes.len() > shown.len() {
            let _ = write!(risk.text, " (and {} more)", changes.len() - shown.len());
        }
        risk.text.push('\n');
        risk.files = changes.iter().map(|d| d.change.path.clone()).collect();
    }
    if since == &record.base_commit && has_git(located, root_dir, mount, record) {
        // A landed graft's delta already holds what its own commits changed,
        // so comparing it with the landed commit covers them (ADR 0060).
        match GraftRepo::open(mount).and_then(|g| g.unintegrated(&located.repo)) {
            Ok(lost) => {
                for l in lost {
                    let line = crate::grafts::describe_lost(&l);
                    let _ = writeln!(risk.text, "  {line}");
                    risk.commits.push(line);
                }
            }
            Err(e) => {
                let _ = writeln!(risk.text, "  cannot inspect the graft's commits: {e}");
            }
        }
    }
    Ok(risk.found())
}

/// Whether virtual graft `record`, mounted at `mount`, has git state yet:
/// its private `.git` (ADR 0008), or the index of its git worktree
/// registration (ADR 0036). Both are built on first use.
pub(crate) fn has_git(
    located: &Located,
    root_dir: &Path,
    mount: &Path,
    record: &GraftRecord,
) -> bool {
    let private = root_dir
        .join("grafts")
        .join(record.id.to_string())
        .join("git");
    private.join("HEAD").is_file()
        || located
            .repo
            .registration(&record.name, mount)
            .is_some_and(|admin| admin.join("index").is_file())
}
