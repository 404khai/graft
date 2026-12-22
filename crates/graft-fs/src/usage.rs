//! Measuring the disk space a directory tree occupies and does not share
//! with anything, and when it was last written.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sys;

/// Allocated bytes of a file or directory, from `st_blocks`.
fn allocated(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

/// One walk's measurements of a tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeUsage {
    /// Allocated bytes of everything under the path, shared blocks included.
    pub allocated: u64,
    /// Allocated bytes no other file shares: what removing the tree frees.
    pub unshared: u64,
    /// The newest modification time of anything under the path (or of the
    /// path itself), in milliseconds since the Unix epoch.
    pub newest_write: Option<i64>,
}

/// What `path` occupies, what of that is unshared, and when it was last
/// written, in one walk on several threads: a build tree has hundreds of
/// thousands of files, each needing its own system call.
///
/// # Errors
///
/// If any entry cannot be read.
pub fn tree_usage(path: &Path) -> io::Result<TreeUsage> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    tree_usage_with(path, threads)
}

/// Bytes of disk used by `path` and everything under it that are not shared
/// with any other file: data blocks a reflink still shares do not count.
///
/// Regular files are measured with `FIEMAP` (Linux) or
/// `ATTR_CMNEXT_PRIVATESIZE` (macOS); where neither is available the
/// allocated size is used, which is exact on filesystems that cannot share
/// blocks. Directories and symlinks count their allocated size. Symlinks
/// are never followed.
///
/// # Errors
///
/// If any entry cannot be read.
pub fn unshared_bytes(path: &Path) -> io::Result<u64> {
    Ok(tree_usage(path)?.unshared)
}

/// One entry's measurements, and whether it is a directory to descend into.
struct Own {
    /// Allocated bytes.
    allocated: u64,
    /// Of those, the bytes no other file shares.
    unshared: u64,
    /// Its modification time in milliseconds since the Unix epoch.
    mtime: Option<i64>,
    /// Whether to descend into it.
    is_dir: bool,
}

/// One entry's own bytes and time, and whether it is a directory to descend
/// into.
fn own_bytes(path: &Path) -> io::Result<Own> {
    let meta = std::fs::symlink_metadata(path)?;
    let allocated = allocated(&meta);
    let unshared = if meta.is_file() {
        sys::unshared_data_bytes(path, allocated)?.unwrap_or(allocated)
    } else {
        allocated
    };
    Ok(Own {
        allocated,
        unshared,
        mtime: meta.modified().ok().and_then(millis),
        is_dir: meta.is_dir(),
    })
}

/// `time` in milliseconds since the Unix epoch, `None` before it.
fn millis(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    Some(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// Shared state of a parallel walk.
struct Walk {
    /// Directories still to list, and how many workers are busy.
    queue: Mutex<(Vec<PathBuf>, usize)>,
    ready: Condvar,
    allocated: AtomicU64,
    unshared: AtomicU64,
    newest: AtomicI64,
    error: Mutex<Option<io::Error>>,
}

impl Walk {
    /// The next directory to list, or `None` when the walk is over (no
    /// work left and nobody busy who could add more, or an error).
    fn next(&self) -> Option<PathBuf> {
        let mut q = lock(&self.queue);
        loop {
            if lock(&self.error).is_some() {
                return None;
            }
            if let Some(dir) = q.0.pop() {
                q.1 += 1;
                return Some(dir);
            }
            if q.1 == 0 {
                return None;
            }
            q = self.ready.wait(q).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Lists `dir`: adds its entries' bytes and times, queues its
    /// subdirectories.
    fn list(&self, dir: &Path) -> io::Result<()> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let own = own_bytes(&path)?;
            self.allocated.fetch_add(own.allocated, Ordering::Relaxed);
            self.unshared.fetch_add(own.unshared, Ordering::Relaxed);
            if let Some(mtime) = own.mtime {
                self.newest.fetch_max(mtime, Ordering::Relaxed);
            }
            if own.is_dir {
                found.push(path);
            }
        }
        if !found.is_empty() {
            lock(&self.queue).0.extend(found);
            self.ready.notify_all();
        }
        Ok(())
    }

    fn work(&self) {
        while let Some(dir) = self.next() {
            let result = self.list(&dir);
            if let Err(e) = result {
                lock(&self.error).get_or_insert(e);
            }
            lock(&self.queue).1 -= 1;
            self.ready.notify_all();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`tree_usage`] on `threads` threads.
fn tree_usage_with(path: &Path, threads: usize) -> io::Result<TreeUsage> {
    let own = own_bytes(path)?;
    let mut usage = TreeUsage {
        allocated: own.allocated,
        unshared: own.unshared,
        newest_write: own.mtime,
    };
    if !own.is_dir {
        return Ok(usage);
    }
    let walk = Walk {
        queue: Mutex::new((vec![path.to_path_buf()], 0)),
        ready: Condvar::new(),
        allocated: AtomicU64::new(own.allocated),
        unshared: AtomicU64::new(own.unshared),
        newest: AtomicI64::new(own.mtime.unwrap_or(i64::MIN)),
        error: Mutex::new(None),
    };
    std::thread::scope(|s| {
        for _ in 1..threads.max(1) {
            s.spawn(|| walk.work());
        }
        walk.work();
    });
    if let Some(e) = walk
        .error
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return Err(e);
    }
    usage.allocated = walk.allocated.into_inner();
    usage.unshared = walk.unshared.into_inner();
    let newest = walk.newest.into_inner();
    usage.newest_write = (newest != i64::MIN).then_some(newest);
    Ok(usage)
}

/// Formats a byte count for people: `0 B`, `4.0 KiB`, `1.2 MiB`.
#[must_use]
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    // Display only; precision loss above 2^53 bytes is irrelevant.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_bytes_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(5 * 1024 * 1024 + 512 * 1024), "5.5 MiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn a_written_file_is_unshared() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), vec![7u8; 1 << 20]).unwrap();
        let n = unshared_bytes(dir.path()).unwrap();
        assert!(n >= 1 << 20, "{n}");
    }

    #[test]
    fn allocated_covers_the_whole_tree_and_includes_unshared() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a"), vec![7u8; 1 << 20]).unwrap();
        std::fs::write(dir.path().join("sub/b"), vec![7u8; 1 << 20]).unwrap();
        let usage = tree_usage(dir.path()).unwrap();
        assert!(usage.allocated >= 2 << 20, "{usage:?}");
        assert!(usage.unshared <= usage.allocated, "{usage:?}");
        assert!(usage.unshared >= 2 << 20, "{usage:?}");
        assert_eq!(usage.unshared, unshared_bytes(dir.path()).unwrap());
    }

    #[test]
    fn the_newest_write_is_the_youngest_entry() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("old"), b"x").unwrap();
        let past = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join("old"))
            .unwrap()
            .set_modified(past)
            .unwrap();
        std::fs::write(dir.path().join("sub/new"), b"x").unwrap();
        let newest = tree_usage(dir.path()).unwrap().newest_write.unwrap();
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap();
        assert!(newest > 1_600_000_000_000, "{newest}");
        assert!(now - newest < 60_000, "{newest} vs {now}");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let big = tempfile::tempdir().unwrap();
        std::fs::write(big.path().join("f"), vec![7u8; 1 << 20]).unwrap();
        std::os::unix::fs::symlink(big.path(), dir.path().join("link")).unwrap();
        assert!(unshared_bytes(dir.path()).unwrap() < 1 << 20);
    }

    #[test]
    fn parallel_and_serial_walks_agree() {
        let dir = tempfile::tempdir().unwrap();
        for d in 0..20 {
            let sub = dir.path().join(format!("d{d}/e{}", d % 3));
            std::fs::create_dir_all(&sub).unwrap();
            for f in 0..15 {
                std::fs::write(sub.join(format!("f{f}")), vec![7u8; 5000 * (f + 1)]).unwrap();
            }
        }
        std::os::unix::fs::symlink("/", dir.path().join("d0/up")).unwrap();
        let serial = tree_usage_with(dir.path(), 1).unwrap();
        assert!(serial.allocated >= 20 * 15 * 5000, "{serial:?}");
        assert_eq!(serial.unshared, serial.allocated);
        for threads in [2, 4, 8, 32] {
            let usage = tree_usage_with(dir.path(), threads).unwrap();
            assert_eq!(usage.allocated, serial.allocated, "{threads} threads");
            assert_eq!(usage.unshared, serial.unshared, "{threads} threads");
            assert_eq!(usage.newest_write, serial.newest_write, "{threads} threads");
        }
    }

    #[test]
    fn a_missing_tree_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(tree_usage_with(&dir.path().join("gone"), 4).is_err());
    }
}
