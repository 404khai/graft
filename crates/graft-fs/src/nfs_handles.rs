//! The write handles of the NFS adapter (ADR 0009, ADR 0061).
//!
//! NFS version 3 has no open or close, so the server keeps one write handle
//! per inode and releases it — journaling the file — once the file has gone
//! idle. Exactly one handle per inode matters: a handle that leaves this
//! table without being released is never seen again, so the file's opens
//! never fall to zero and its bytes are never journaled.
//!
//! The table is kept apart from the server so that its rules are tested on
//! every platform, not only where a graft can be mounted over NFS.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use crate::view::Ino;

/// Inode -> (write handle, time of its last write).
#[derive(Debug, Default)]
pub(crate) struct NfsHandles {
    by_ino: HashMap<Ino, (u64, Instant)>,
}

impl NfsHandles {
    /// The handle tracked for `ino`, marked as used now, if there is one.
    pub(crate) fn use_now(&mut self, ino: Ino) -> Option<u64> {
        let (fh, at) = self.by_ino.get_mut(&ino)?;
        *at = Instant::now();
        Some(*fh)
    }

    /// Tracks `fh` for `ino`, or returns it back when the inode already has
    /// a handle: the caller must release a returned handle, which leaves the
    /// tracked one to journal the file when it goes idle.
    pub(crate) fn track(&mut self, ino: Ino, fh: u64) -> Option<u64> {
        match self.by_ino.entry(ino) {
            Entry::Occupied(mut e) => {
                e.get_mut().1 = Instant::now();
                Some(fh)
            }
            Entry::Vacant(e) => {
                e.insert((fh, Instant::now()));
                None
            }
        }
    }

    /// Removes and returns the handles of files idle for at least `idle`.
    pub(crate) fn take_idle(&mut self, idle: Duration) -> Vec<u64> {
        let now = Instant::now();
        let due: Vec<Ino> = self
            .by_ino
            .iter()
            .filter(|(_, (_, at))| now.duration_since(*at) >= idle)
            .map(|(ino, _)| *ino)
            .collect();
        due.into_iter()
            .filter_map(|ino| self.by_ino.remove(&ino).map(|(fh, _)| fh))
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
        assert_eq!(handles.use_now(7), Some(100));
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
        assert_eq!(handles.use_now(3), Some(9));
        assert_eq!(handles.take_idle(Duration::ZERO), vec![9]);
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
