//! Measurement primitives beyond wall time: the peak resident set size of a
//! child process, the inode use of a volume, and how many entries (files,
//! directories, symlinks) a tree holds.
//!
//! Peak RSS comes from the platform's `time` (GNU `-f %M` in KiB, BSD `-l` in
//! bytes). It is measured on its own run, never inside a timed sample, so the
//! wrapper's own process costs do not pollute a timing.
//!
//! Inode counts come from `df -P -i`, which reports real numbers on ext4 and
//! XFS and placeholders on btrfs and APFS; those report `None`, and the
//! harness falls back to counting entries by walking the tree.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};

/// Wall time and peak RSS of one child process.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    /// Wall time from spawn to exit (measured by this process).
    pub elapsed: Duration,
    /// The child's peak resident set size, where the platform reports one.
    pub rss_bytes: Option<u64>,
}

const RSS_MARKER: &str = "graft-bench-rss";

/// Runs `cmd` to completion and reports its wall time and peak RSS.
///
/// Output is discarded; use this only where the command's output is not
/// needed. Errors carry the command's stderr.
///
/// # Errors
///
/// If the wrapper or the command cannot be spawned, or the command fails.
pub fn peak(cmd: &mut Command) -> anyhow::Result<Peak> {
    let wrapper = Path::new("/usr/bin/time");
    let rss = wrapper.exists() && !cfg!(target_os = "macos");
    let started = Instant::now();
    if rss {
        // GNU time writes only the format to the file, keeping the child's
        // own stderr out of the way.
        let report = tempfile_path("rss");
        let mut w = Command::new(wrapper);
        w.arg("-o")
            .arg(&report)
            .arg("-f")
            .arg(format!("{RSS_MARKER} %M"))
            .arg("--")
            .arg(cmd.get_program())
            .args(cmd.get_args())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        copy_env(cmd, &mut w);
        let out = w.output().with_context(|| "running /usr/bin/time")?;
        let text = std::fs::read_to_string(&report).unwrap_or_default();
        let _ = std::fs::remove_file(&report);
        if !out.status.success() {
            bail!(
                "command failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let kib = text
            .lines()
            .find_map(|l| l.trim().strip_prefix(RSS_MARKER))
            .and_then(|v| v.trim().parse::<u64>().ok());
        return Ok(Peak {
            elapsed: started.elapsed(),
            rss_bytes: kib.map(|k| k * 1024),
        });
    }
    // No GNU time (macOS, or a minimal image): run it plainly.
    let out = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .with_context(|| "running the command")?;
    if !out.status.success() {
        bail!(
            "command failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(Peak {
        elapsed: started.elapsed(),
        rss_bytes: None,
    })
}

/// Applies `cmd`'s working directory and environment to `w`, so the wrapper
/// runs the command exactly as it would have run.
fn copy_env(cmd: &Command, w: &mut Command) {
    if let Some(dir) = cmd.get_current_dir() {
        w.current_dir(dir);
    }
    for (key, value) in cmd.get_envs() {
        match value {
            Some(value) => {
                w.env(key, value);
            }
            None => {
                w.env_remove(key);
            }
        }
    }
}

fn tempfile_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("graft-bench-{tag}-{}", std::process::id()))
}

/// Used and free space, and used inodes, on the volume holding a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    /// Bytes the unprivileged user can still write.
    pub free_bytes: u64,
    /// Inodes in use on the whole volume, where the filesystem reports them.
    pub used_inodes: Option<u64>,
    /// Inodes the filesystem can hold, where it reports them.
    pub total_inodes: Option<u64>,
}

/// Reads [`Volume`] for `path`.
///
/// # Errors
///
/// If free space or the inode counters cannot be read.
pub fn volume(path: &Path) -> anyhow::Result<Volume> {
    let free_bytes = graft_fs::available_bytes(path).with_context(|| "reading free space")?;
    let out = Command::new("df")
        .arg("-P")
        .arg("-i")
        .arg(path)
        .output()
        .with_context(|| "running df -P -i")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let row = text.lines().nth(1).unwrap_or_default();
    let fields: Vec<&str> = row.split_whitespace().collect();
    // Filesystem Inodes IUsed IFree IUse% Mounted-on
    let number = |i: usize| -> Option<u64> { fields.get(i).and_then(|f| f.parse().ok()) };
    let (total_inodes, used_inodes) = match (number(1), number(2)) {
        // btrfs and APFS report 0 (or a placeholder) here; do not trust it.
        (Some(total), Some(used)) if total > 0 && used <= total => (Some(total), Some(used)),
        _ => (None, None),
    };
    Ok(Volume {
        free_bytes,
        used_inodes,
        total_inodes,
    })
}

/// Entries under every path, counting each entry once even where the paths
/// nest: a graft's workspace lives inside its `$GRAFT_HOME`, so counting the
/// home and the workspace naively would count the tree twice.
///
/// # Errors
///
/// If a directory cannot be read.
pub fn count_entries_union(paths: &[PathBuf]) -> anyhow::Result<u64> {
    let mut roots: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    roots.sort_by_key(|p| p.components().count());
    let mut kept: Vec<&Path> = Vec::new();
    for root in roots {
        if kept.iter().any(|k| root.starts_with(k)) {
            continue;
        }
        kept.push(root);
    }
    let mut total = 0;
    for root in kept {
        total += count_entries(root)?;
    }
    Ok(total)
}

/// Entries under `path`: every file, directory and symlink, without
/// following symlinks and without reading file contents. `.git` is included:
/// its inodes are disk and inode use like any other.
///
/// # Errors
///
/// If a directory cannot be read.
pub fn count_entries(path: &Path) -> anyhow::Result<u64> {
    let mut total = 1; // the directory itself
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
        };
        for entry in entries {
            let entry = entry?;
            let meta = entry.metadata()?;
            total += 1;
            if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_entries_including_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/one"), "x").unwrap();
        std::fs::write(dir.path().join("a/b/two"), "x").unwrap();
        // root, a, a/b, a/one, a/b/two
        assert_eq!(count_entries(dir.path()).unwrap(), 5);
    }

    #[test]
    fn union_counts_nested_roots_once() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let ws = home.join("mounts/w");
        std::fs::create_dir_all(ws.join("a")).unwrap();
        std::fs::write(ws.join("a/f"), "x").unwrap();
        std::fs::write(home.join("db"), "x").unwrap();
        // home, mounts, w, a, a/f, db = 6; the workspace is inside home.
        assert_eq!(
            count_entries_union(&[ws.clone(), home.clone()]).unwrap(),
            6,
            "the nested workspace must not be counted twice"
        );
        assert_eq!(count_entries_union(&[ws, home]).unwrap(), 6);
    }

    #[test]
    fn volumes_report_free_space() {
        let dir = tempfile::tempdir().unwrap();
        let v = volume(dir.path()).unwrap();
        assert!(v.free_bytes > 0);
    }

    #[test]
    fn peak_reports_time_and_rss_on_linux() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "true"]);
        let p = peak(&mut cmd).unwrap();
        assert!(p.elapsed.as_secs_f64() >= 0.0);
        if cfg!(target_os = "linux") && Path::new("/usr/bin/time").exists() {
            assert!(p.rss_bytes.unwrap_or(0) > 0);
        }
    }
}
