//! Processes working inside a graft's directory.
//!
//! `graft prune` deletes that directory, so a process living in it — a `vite`
//! dev server, a `cargo watch`, a shell someone left there — loses its files
//! under it and fails on its next read or write. Prune asks this module first
//! and refuses, naming what it found, unless `--discard` says to go ahead
//! (ADR 0074). Nothing here signals or stops a process.
//!
//! Linux reads `/proc`: a process's `cwd`, `exe` and `fd/*` links are
//! resolved by the kernel, so a path found there is the file itself, not a
//! name that may point somewhere else. macOS has no `/proc`; there `lsof -F
//! pcfn` reports the same kinds of path, needs no root, and keeps this crate
//! free of `unsafe` FFI to libproc.
//!
//! Neither reading is complete. On Linux another user's process is not
//! readable; on macOS `lsof` does not list other users' processes without
//! root; and on both, a file mapped into a process with no descriptor open is
//! seen on macOS (`mem`) but not on Linux. A scan that cannot look at all
//! reports [`Scan::Unsupported`] rather than claiming the directory is free.
//! `GRAFT_INUSE_SCANNER` = `proc`, `lsof` or `off` overrides the choice.

use std::path::{Path, PathBuf};

/// How a process is inside the directory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Held {
    /// Its working directory is there: every relative path it opens lands in it.
    Cwd,
    /// It is running a program from there.
    Executable,
    /// It has a file there open (or, on macOS, mapped).
    File,
}

impl Held {
    fn describe(self) -> &'static str {
        match self {
            Self::Cwd => "working directory",
            Self::Executable => "executable",
            Self::File => "open file",
        }
    }
}

/// One process found inside the directory.
#[derive(Clone, Debug)]
pub(crate) struct Holder {
    /// Its process ID.
    pub pid: u32,
    /// Its command: a command line on Linux, the command name from `lsof` on
    /// macOS.
    pub command: String,
    /// The path inside the directory that put it here.
    pub path: PathBuf,
    /// How it holds that path.
    pub held: Held,
}

/// What a scan found.
pub(crate) enum Scan {
    /// The scan could look, and found these (empty when nothing holds it).
    Looked(Vec<Holder>),
    /// The scan could not look at all, for this reason.
    Unsupported(String),
}

/// Which reading of the system to use.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scanner {
    Auto,
    Proc,
    Lsof,
    Off,
}

/// Overrides the reading; mostly so the `lsof` path can be tested anywhere.
const ENV: &str = "GRAFT_INUSE_SCANNER";

fn scanner() -> Scanner {
    match std::env::var(ENV).ok().as_deref().map(str::trim) {
        Some("proc") => Scanner::Proc,
        Some("lsof") => Scanner::Lsof,
        Some("off") => Scanner::Off,
        _ => Scanner::Auto,
    }
}

/// Processes whose working directory, executable or an open file is inside
/// `dir`, ignoring this process and the `skip` pids.
pub(crate) fn inside(dir: &Path, skip: &[u32]) -> Scan {
    let dir = match dir.canonicalize() {
        Ok(dir) => dir,
        Err(e) => return Scan::Unsupported(format!("could not resolve {}: {e}", dir.display())),
    };
    match scanner() {
        Scanner::Off => Scan::Unsupported("the check is off (GRAFT_INUSE_SCANNER=off)".to_owned()),
        Scanner::Lsof => match lsof(&dir, skip) {
            Some(found) => Scan::Looked(found),
            None => Scan::Unsupported("lsof is not available".to_owned()),
        },
        Scanner::Proc => match procfs(&dir, skip) {
            Some(found) => Scan::Looked(found),
            None => Scan::Unsupported("/proc is not readable".to_owned()),
        },
        // No /proc on macOS: fall back to lsof rather than claim the
        // directory is free.
        Scanner::Auto => match procfs(&dir, skip).or_else(|| lsof(&dir, skip)) {
            Some(found) => Scan::Looked(found),
            None => {
                Scan::Unsupported("no /proc and no lsof, so processes could not be read".to_owned())
            }
        },
    }
}

/// One line per holder, for a refusal that names what it found.
pub(crate) fn lines(found: &[Holder]) -> Vec<String> {
    found
        .iter()
        .map(|h| {
            format!(
                "  pid {} ({}) {} {}",
                h.pid,
                h.command,
                h.held.describe(),
                h.path.display()
            )
        })
        .collect()
}

/// Whether `path`, absolute and already resolved, is inside `dir`.
fn within(path: &Path, dir: &Path) -> bool {
    path.is_absolute() && path.starts_with(dir)
}

/// `/proc` reports a removed file as `/path (deleted)`.
fn unsuffix(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(stripped) => PathBuf::from(stripped),
        None => path,
    }
}

/// Keeps a command readable on one line.
fn shorten(command: &str) -> String {
    const MAX: usize = 72;
    if command.chars().count() <= MAX {
        return command.to_owned();
    }
    let mut out: String = command.chars().take(MAX).collect();
    out.push('…');
    out
}

/// The command line of a process, or its name when it has no arguments.
fn command(pid: u32) -> String {
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let words: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|arg| !arg.is_empty())
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect();
    if words.is_empty() {
        return match std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            Ok(name) => shorten(name.trim()),
            Err(_) => "?".to_owned(),
        };
    }
    shorten(&words.join(" "))
}

/// Reads `/proc`; `None` when there is no `/proc` to read.
fn procfs(dir: &Path, skip: &[u32]) -> Option<Vec<Holder>> {
    let entries = std::fs::read_dir("/proc").ok()?;
    let me = std::process::id();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == me || skip.contains(&pid) {
            continue;
        }
        if let Some(holder) = proc_holder(pid, dir) {
            found.push(holder);
        }
    }
    found.sort_by_key(|h| h.pid);
    Some(found)
}

fn proc_holder(pid: u32, dir: &Path) -> Option<Holder> {
    let link = |what: &str| std::fs::read_link(format!("/proc/{pid}/{what}")).ok();
    let (path, held) = if let Some(path) = link("cwd").map(unsuffix).filter(|p| within(p, dir)) {
        (path, Held::Cwd)
    } else if let Some(path) = link("exe").map(unsuffix).filter(|p| within(p, dir)) {
        (path, Held::Executable)
    } else {
        (open_file(pid, dir)?, Held::File)
    };
    Some(Holder {
        pid,
        command: command(pid),
        path,
        held,
    })
}

/// The first open file of `pid` that lives inside `dir`.
fn open_file(pid: u32, dir: &Path) -> Option<PathBuf> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    let mut paths: Vec<PathBuf> = fds
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok())
        .map(unsuffix)
        .filter(|path| within(path, dir))
        .collect();
    paths.sort();
    paths.into_iter().next()
}

/// Reads `lsof`; `None` when it could not run at all.
fn lsof(dir: &Path, skip: &[u32]) -> Option<Vec<Holder>> {
    use std::process::{Command, Stdio};
    let out = Command::new("lsof")
        // No name lookups, no port names, no warnings on stderr, and one
        // field per line: pid, command, descriptor, name.
        .args(["-n", "-P", "-w", "-F", "pcfn"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // lsof exits 1 for a listing it could only finish in part (a process it
    // could not read); what it did see is still on stdout.
    let code = out.status.code().unwrap_or(-1);
    if code > 1 {
        return None;
    }
    Some(parse_lsof(&String::from_utf8_lossy(&out.stdout), dir, skip))
}

/// Reads `lsof -F pcfn` output: `p<pid>`, `c<command>`, `f<descriptor>`, and
/// `n<path>` for the `f` before it.
fn parse_lsof(text: &str, dir: &Path, skip: &[u32]) -> Vec<Holder> {
    let me = std::process::id();
    let mut found = Vec::new();
    let mut pid: Option<u32> = None;
    let mut command = String::new();
    let mut pending: Option<Held> = None;
    let mut best: Option<(Held, PathBuf)> = None;
    for line in text.lines() {
        let Some((tag, value)) = line.split_at_checked(1) else {
            continue;
        };
        match tag {
            "p" => {
                if let Some(pid) = pid.take() {
                    settle(&mut found, pid, &command, best.take());
                }
                command.clear();
                pending = None;
                pid = value
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|pid| *pid != me && !skip.contains(pid));
            }
            "c" if pid.is_some() && command.is_empty() => value.clone_into(&mut command),
            "f" => pending = descriptor(value),
            "n" => {
                if let (Some(held), Some(_)) = (pending, pid) {
                    let path = PathBuf::from(value);
                    // lsof lists every open file: keep the ones inside.
                    if within(&path, dir)
                        && best.as_ref().is_none_or(|(had, _)| rank(held) < rank(*had))
                    {
                        best = Some((held, path));
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(pid) = pid {
        settle(&mut found, pid, &command, best.take());
    }
    found.sort_by_key(|h| h.pid);
    found
}

fn settle(found: &mut Vec<Holder>, pid: u32, command: &str, best: Option<(Held, PathBuf)>) {
    if let Some((held, path)) = best {
        found.push(Holder {
            pid,
            command: shorten(command),
            path,
            held,
        });
    }
}

/// What an `lsof` descriptor line means, for the kinds that can be inside.
fn descriptor(value: &str) -> Option<Held> {
    match value {
        "cwd" => Some(Held::Cwd),
        "txt" => Some(Held::Executable),
        "mem" | "MMAP" => Some(Held::File),
        other if other.chars().all(|c| c.is_ascii_digit()) => Some(Held::File),
        _ => None,
    }
}

/// The working directory says more about why a process is there than one of
/// its files, so it wins when a process holds several.
fn rank(held: Held) -> u8 {
    match held {
        Held::Cwd => 0,
        Held::Executable => 1,
        Held::File => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsof_output_names_the_path_inside_and_ignores_the_rest() {
        let text = "\
p100
cbash
fcwd
n/tmp/graft-a/web
p200
cnode
fcwd
n/tmp/elsewhere
f12
n/tmp/graft-a/web/vite.config.ts
p300
cgit
f3
n/tmp/graft-a
p400
ccargo
fcwd
n/tmp/graft-a
f9
n/tmp/graft-a/target/debug/app
";
        let found = parse_lsof(text, Path::new("/tmp/graft-a"), &[]);
        assert_eq!(found.len(), 4, "{found:#?}");
        assert_eq!(
            (found[0].pid, found[0].held, found[0].command.as_str()),
            (100, Held::Cwd, "bash")
        );
        assert_eq!(found[0].path, PathBuf::from("/tmp/graft-a/web"));
        // Its working directory is elsewhere; one open file is inside.
        assert_eq!((found[1].pid, found[1].held), (200, Held::File));
        assert_eq!(
            found[1].path,
            PathBuf::from("/tmp/graft-a/web/vite.config.ts")
        );
        // A directory held open is inside too.
        assert_eq!((found[2].pid, found[2].held), (300, Held::File));
        assert_eq!(found[2].path, PathBuf::from("/tmp/graft-a"));
        // Both are inside, and the working directory is the one named.
        assert_eq!((found[3].pid, found[3].held), (400, Held::Cwd));
        assert_eq!(found[3].path, PathBuf::from("/tmp/graft-a"));
        let found = parse_lsof(text, Path::new("/tmp/graft-a"), &[400]);
        assert!(found.iter().all(|h| h.pid != 400), "{found:#?}");
        let found = parse_lsof(text, Path::new("/tmp/elsewhere"), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 200);
        assert_eq!(found[0].held, Held::Cwd);
    }

    #[test]
    fn a_directory_name_that_merely_starts_the_same_is_not_inside() {
        let text = "p10\ncsh\nfcwd\nn/tmp/graft-ab\n";
        assert!(parse_lsof(text, Path::new("/tmp/graft-a"), &[]).is_empty());
    }
}
