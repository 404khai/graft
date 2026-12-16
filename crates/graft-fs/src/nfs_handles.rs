//! The write handles of the NFS adapter (ADR 0009, ADR 0061, ADR 0067).
//!
//! NFS version 3 has no open or close, so the server keeps one write handle
//! per inode and releases it — journaling the file — once the file has gone
//! idle. Exactly one handle per inode matters: a handle that leaves this
//! table without being released is never seen again, so the file's opens
//! never fall to zero and its bytes are never journaled. A handle a
//! procedure is *using* matters just as much: an idle sweep that takes it
//! while a write is still landing closes the handle under that write, and
//! the bytes are dropped (ADR 0067).
//!
//! The table is kept apart from the server so that its rules are tested on
//! every platform, not only where a graft can be mounted over NFS.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use crate::view::Ino;

/// One inode's write handle.
#[derive(Debug)]
struct Tracked {
    fh: u64,
    /// Time of the last write or of the last procedure to finish with it.
    at: Instant,
    /// Procedures using it now. A handle in use is never released: they are
    /// about to write through it or have just written and not yet returned.
    in_use: usize,
}

/// Inode -> write handle.
#[derive(Debug, Default)]
pub(crate) struct NfsHandles {
    by_ino: HashMap<Ino, Tracked>,
}

impl NfsHandles {
    /// Marks the handle tracked for `ino` as in use now, and returns it.
    ///
    /// The caller must [`end`](Self::end) it: until it does, the handle is
    /// never released, so the write the caller is about to make cannot be
    /// closed out from under it.
    pub(crate) fn begin(&mut self, ino: Ino) -> Option<u64> {
        let tracked = self.by_ino.get_mut(&ino)?;
        tracked.at = Instant::now();
        tracked.in_use += 1;
        Some(tracked.fh)
    }

    /// Marks the procedure begun by [`begin`](Self::begin) as done, so the
    /// handle can be journaled once the file goes idle.
    pub(crate) fn end(&mut self, ino: Ino) {
        if let Some(tracked) = self.by_ino.get_mut(&ino) {
            tracked.in_use = tracked.in_use.saturating_sub(1);
            tracked.at = Instant::now();
        }
    }

    /// Tracks `fh` for `ino`, or returns it back when the inode already has
    /// a handle: the caller must release a returned handle, which leaves the
    /// tracked one to journal the file when it goes idle.
    pub(crate) fn track(&mut self, ino: Ino, fh: u64) -> Option<u64> {
        match self.by_ino.entry(ino) {
            Entry::Occupied(mut e) => {
                e.get_mut().at = Instant::now();
                Some(fh)
            }
            Entry::Vacant(e) => {
                e.insert(Tracked {
                    fh,
                    at: Instant::now(),
                    in_use: 0,
                });
                None
            }
        }
    }

    /// Removes and returns the handles of files idle for at least `idle`
    /// and not in use.
    pub(crate) fn take_idle(&mut self, idle: Duration) -> Vec<u64> {
        let now = Instant::now();
        let due: Vec<Ino> = self
            .by_ino
            .iter()
            .filter(|(_, t)| t.in_use == 0 && now.duration_since(t.at) >= idle)
            .map(|(ino, _)| *ino)
            .collect();
        due.into_iter()
            .filter_map(|ino| self.by_ino.remove(&ino).map(|t| t.fh))
            .collect()
    }

    /// How many inodes have a handle.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_ino.len()
    }
}

#[cfg(test)]
mod tests {
    use super::NfsHandles;
    use std::time::Duration;

    #[test]
    fn a_second_handle_for_an_inode_is_handed_back() {
        let mut handles = NfsHandles::default();
        assert_eq!(handles.track(7, 100), None, "the first handle is tracked");
        assert_eq!(handles.begin(7), Some(100));
        handles.end(7);
        assert_eq!(
            handles.track(7, 101),
            Some(101),
            "a second handle is not tracked, so it cannot be lost"
        );
        assert_eq!(handles.len(), 1);
        assert_eq!(
            handles.take_idle(Duration::ZERO),
            vec![100],
            "the tracked handle is the one released"
        );
        assert_eq!(handles.len(), 0);
    }

    #[test]
    fn a_handle_in_use_is_not_taken_until_it_is_idle() {
        let mut handles = NfsHandles::default();
        handles.track(3, 9);
        assert_eq!(handles.take_idle(Duration::from_secs(3600)), Vec::new());
        assert_eq!(handles.begin(3), Some(9));
        assert_eq!(handles.take_idle(Duration::ZERO), Vec::new());
        handles.end(3);
        assert_eq!(handles.take_idle(Duration::ZERO), vec![9]);
    }

    /// ADR 0067: a journal sync (what `graft diff`, `graft status` and
    /// Integrate do) takes every idle handle, including one whose write has
    /// only just been picked up. Releasing that handle closes it under the
    /// write, which then fails with `EBADF` and is never journaled.
    #[test]
    fn a_handle_a_procedure_is_using_is_never_taken() {
        let mut handles = NfsHandles::default();
        handles.track(11, 70);
        assert_eq!(handles.begin(11), Some(70), "a write picks it up");
        assert_eq!(
            handles.take_idle(Duration::ZERO),
            Vec::new(),
            "a sync must not close a handle a write is landing through"
        );
        // Two procedures can share one handle's use.
        assert_eq!(handles.begin(11), Some(70));
        handles.end(11);
        assert_eq!(handles.take_idle(Duration::ZERO), Vec::new());
        handles.end(11);
        assert_eq!(handles.take_idle(Duration::ZERO), vec![70]);
    }

    #[test]
    fn every_idle_inode_is_taken_once() {
        let mut handles = NfsHandles::default();
        for ino in 1..=5 {
            assert_eq!(handles.track(ino, ino * 10), None);
        }
        let mut taken = handles.take_idle(Duration::ZERO);
        taken.sort_unstable();
        assert_eq!(taken, vec![10, 20, 30, 40, 50]);
        assert_eq!(handles.take_idle(Duration::ZERO), Vec::new());
    }
}
