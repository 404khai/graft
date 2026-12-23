//! Claims admission for virtual grafts' writes (ADR 0018).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use graft_core::{ClaimScope, GraftId};
use graft_fs::Admission;
use graft_root::Repo;
use graft_store::ClaimRow;
use graft_store::Store;

/// Admits each journaled write of a Root's grafts against other live
/// grafts' claims, with graft-sched. Claims are soft: if the store cannot
/// be read, writes are admitted (with a warning) rather than lost.
#[derive(Debug)]
pub struct ClaimsAdmission {
    root_dir: PathBuf,
    /// One connection, opened once: a write workload opens one per file
    /// otherwise, and each open returns before any SQL runs.
    store: Mutex<Option<Store>>,
    /// Who claims what, and the write counter when it was read. A write
    /// reads this instead of the store, so a workload of small files costs
    /// one query per `CLAIMS_TTL` rather than one per write.
    claims: Mutex<Option<(u64, Vec<ClaimRow>)>>,
    /// Writes admitted since the process started.
    writes: AtomicU64,
}

/// How stale the claim view a write is admitted against may be. Claims are
/// soft (ADR 0018): the worst a stale view does is admit a write a claim
/// registered microseconds earlier would have questioned.
const CLAIMS_TTL: u64 = 512;

impl ClaimsAdmission {
    /// Admission for the Root at `root_dir` (`$GRAFT_HOME/roots/<id>`).
    #[must_use]
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            store: Mutex::new(None),
            claims: Mutex::new(None),
            writes: AtomicU64::new(0),
        }
    }

    /// The live claims, re-read from the store at most once per
    /// [`CLAIMS_TTL`] writes.
    fn claims(&self) -> Result<Vec<ClaimRow>, String> {
        let n = self.writes.fetch_add(1, Ordering::Relaxed);
        let mut cached = self
            .claims
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, rows)) = cached.as_ref()
            && n.wrapping_sub(*at) < CLAIMS_TTL
        {
            return Ok(rows.clone());
        }
        let rows = self.with_store(|store| store.live_claims(None).map_err(|e| e.to_string()))?;
        *cached = Some((n, rows.clone()));
        Ok(rows)
    }

    /// Runs `f` against the Root's store, opening it once.
    fn with_store<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
        let mut slot = self
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(Store::open(&self.root_dir).map_err(|e| e.to_string())?);
        }
        let store = slot.as_mut().ok_or_else(|| "no store".to_owned())?;
        f(store)
    }

    fn check(
        &self,
        graft: GraftId,
        path: &[u8],
        contents: &Path,
    ) -> Result<Result<(), String>, String> {
        let shown = String::from_utf8_lossy(path).into_owned();
        let claims = self.claims()?;
        let record = self.with_store(|store| {
            store
                .graft_by_id(graft)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("no graft {graft}"))
        })?;
        // Nothing another graft claims here or above here: no need to read
        // the file and compare symbols.
        if claims
            .iter()
            .filter(|c| covers(c, &shown))
            .all(|c| c.graft_id == graft)
        {
            return Ok(Ok(()));
        }
        let root = self.with_store(|store| store.root().map_err(|e| e.to_string()))?;
        let repo = Repo::discover(&root.path).map_err(|e| e.to_string())?;
        let rel = graft_core::path_from_bytes(path.to_vec());
        let old = repo
            .read_file_at(&record.base_commit, &rel)
            .map_err(|e| e.to_string())?;
        let new = std::fs::read(contents).map_err(|e| e.to_string())?;
        if new.is_empty() && old.is_some() {
            // `open(O_TRUNC)` then `write`: the emptied file can be journaled
            // before its new contents arrive (NFS). Those are checked when
            // they are journaled. A file that did not exist has nothing to
            // wait for, so a claim on its path is answered now: a directory
            // claim covers the files created under it (ADR 0090).
            return Ok(Ok(()));
        }
        let changed = graft_radar::symbols::changed_symbols(&rel, old.as_deref(), Some(&new));
        let all: Vec<graft_sched::admission::Claim> = claims
            .into_iter()
            .map(|c| graft_sched::admission::Claim {
                graft: c.graft,
                path: PathBuf::from(c.path),
                symbol: c.symbol,
                scope: c.scope,
                plan: c.plan,
            })
            .collect();
        let mine = all
            .iter()
            .filter(|c| c.graft == record.name.as_str())
            .find_map(|c| c.plan.clone());
        let verdict = graft_sched::admission::admit(
            record.name.as_str(),
            mine.as_ref(),
            &rel,
            changed.as_ref(),
            &all,
        );
        if verdict == graft_sched::admission::Verdict::Allowed {
            return Ok(Ok(()));
        }
        let text = verdict.describe();
        self.with_store(|store| {
            store
                .record_admission(record.name.as_str(), &shown, &text)
                .map_err(|e| e.to_string())
        })?;
        Ok(Err(text))
    }
}

/// Whether claim `c` covers the written path `path`, component by
/// component: the file itself, or any file under a claimed directory.
fn covers(c: &ClaimRow, path: &str) -> bool {
    match c.scope {
        ClaimScope::File => c.path == path,
        ClaimScope::Prefix => Path::new(path).starts_with(Path::new(&c.path)),
    }
}

impl Admission for ClaimsAdmission {
    fn admit(&self, graft: GraftId, path: &[u8], contents: &Path) -> Result<(), String> {
        match self.check(graft, path, contents) {
            Ok(verdict) => verdict,
            Err(e) => {
                tracing::warn!(error = %e, "claims admission could not run; write admitted");
                Ok(())
            }
        }
    }
}
