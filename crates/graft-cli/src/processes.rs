//! Processes working inside a graft's directory, and the TCP ports they
//! listen on: one reading of the process table for both questions.
//!
//! `graft prune` deletes that directory, so a process living in it — a `vite`
//! dev server, a `cargo watch`, a shell someone left there — loses its files
//! under it and fails on its next read or write. Prune asks this module first
//! and refuses, naming what it found, unless `--discard` says to go ahead
//! (ADR 0077). `graft ports` asks it which port belongs to which graft
//! (ADR 0083): a dev server is a process in a graft holding a port, and two
//! grafts quietly landing on neighbouring ports is a collision no file-level
//! view can see. Nothing here signals or stops a process.
//!
//! Linux reads `/proc`: a process's `cwd`, `exe` and `fd/*` links are
//! resolved by the kernel, so a path found there is the file itself, not a
//! name that may point somewhere else, and a socket's inode in `/proc/net/tcp`
//! names the process holding it. macOS has no `/proc`; there `lsof -F pcfn`
//! reports the same kinds of path and `lsof -iTCP -sTCP:LISTEN` the ports,
//! both need no root, and both keep this crate free of `unsafe` FFI to
//! libproc.
//!
//! Neither reading is complete. On Linux another user's process is not
//! readable; on macOS `lsof` does not list other users' processes without
//! root; and on both, a file mapped into a process with no descriptor open is
//! seen on macOS (`mem`) but not on Linux. The Linux reading still sees every
//! listening socket, so it can say how many belong to processes it could not
//! name; the macOS one cannot, and says so. A scan that cannot look at all
//! reports [`Scan::Unsupported`] rather than claiming the directory is free.
//! `GRAFT_INUSE_SCANNER` = `proc`, `lsof` or `off` overrides the choice for
//! both questions.

use std::collections::{HashMap, HashSet};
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
    pub(crate) fn describe(self) -> &'static str {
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
pub(crate) enum Scan<T> {
    /// The scan could look, and found this (empty when nothing holds it).
    Looked(T),
    /// The scan could not look at all, for this reason.
    Unsupported(String),
}

/// One process listening on a TCP port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listener {
    /// The port it listens on.
    pub port: u16,
    /// Its process ID.
    pub pid: u32,
    /// Its command, as [`Holder`]'s: a command line on Linux, the command
    /// name from `lsof` on macOS.
    pub command: String,
    /// Its working directory, when the reading can find it. This is what
    /// ties a listening process to a graft.
    pub dir: Option<PathBuf>,
}

/// What [`listening`] found.
#[derive(Clone, Debug)]
pub(crate) struct Listening {
    /// One entry per process and port, in port order.
    pub listeners: Vec<Listener>,
    /// Every listening port the reading saw, including ports held by a
    /// process it could not attribute. Sorted and deduplicated.
    pub ports: Vec<u16>,
    /// Listening sockets the reading saw but could not attribute to a
    /// process, i.e. one it cannot read. `None` when the reading cannot
    /// tell (macOS `lsof` without root silently lists only the caller's
    /// processes), which is not the same as zero.
    pub unattributed: Option<usize>,
    /// The reading that answered: `proc` or `lsof`.
    pub reading: &'static str,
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
pub(crate) fn inside(dir: &Path, skip: &[u32]) -> Scan<Vec<Holder>> {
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

/// Every process listening on a TCP port, with its working directory, and
/// how many listening sockets the reading could not attribute to a process.
pub(crate) fn listening() -> Scan<Listening> {
    match scanner() {
        Scanner::Off => Scan::Unsupported("the check is off (GRAFT_INUSE_SCANNER=off)".to_owned()),
        Scanner::Lsof => match lsof_listeners() {
            Some(found) => Scan::Looked(found),
            None => Scan::Unsupported("lsof is not available".to_owned()),
        },
        Scanner::Proc => match proc_listeners() {
            Some(found) => Scan::Looked(found),
            None => Scan::Unsupported("/proc/net/tcp is not readable".to_owned()),
        },
        // No /proc on macOS: fall back to lsof rather than claim no port is
        // held.
        Scanner::Auto => match proc_listeners().or_else(lsof_listeners) {
            Some(found) => Scan::Looked(found),
            None => Scan::Unsupported(
                "no /proc/net/tcp and no lsof, so listening ports could not be read".to_owned(),
            ),
        },
    }
}

/// Reads `/proc`; `None` when the socket tables are not there to read.
fn proc_listeners() -> Option<Listening> {
    let sockets = proc_sockets()?;
    let me = std::process::id();
    let mut listeners: Vec<Listener> = Vec::new();
    let mut attributed: HashSet<u64> = HashSet::new();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Some(fds) = pid_sockets(pid) else {
            continue;
        };
        let mut held: Vec<u16> = fds
            .iter()
            .filter_map(|inode| sockets.get(inode).copied())
            .collect();
        held.sort_unstable();
        held.dedup();
        if held.is_empty() {
            continue;
        }
        attributed.extend(fds.iter().filter(|inode| sockets.contains_key(inode)));
        let command = command(pid);
        let dir = cwd(pid);
        for port in held {
            listeners.push(Listener {
                port,
                pid,
                command: command.clone(),
                dir: dir.clone(),
            });
        }
    }
    listeners.sort_by_key(|l| (l.port, l.pid));
    let mut ports: Vec<u16> = sockets.values().copied().collect();
    ports.sort_unstable();
    ports.dedup();
    Some(Listening {
        listeners,
        ports,
        unattributed: Some(sockets.len() - attributed.len()),
        reading: "proc",
    })
}

/// The sockets `pid` holds, as kernel inode numbers: `/proc/<pid>/fd/*` is a
/// link to `socket:[<inode>]` for each one.
fn pid_sockets(pid: u32) -> Option<Vec<u64>> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    let mut inodes = Vec::new();
    for fd in fds.flatten() {
        let Ok(target) = std::fs::read_link(fd.path()) else {
            continue;
        };
        let Some(number) = target
            .to_str()
            .and_then(|t| t.strip_prefix("socket:["))
            .and_then(|t| t.strip_suffix(']'))
        else {
            continue;
        };
        if let Ok(inode) = number.parse::<u64>() {
            inodes.push(inode);
        }
    }
    Some(inodes)
}

/// Every listening TCP socket in `/proc/net/tcp` and `/proc/net/tcp6`, as
/// inode to port; `None` when neither table can be read.
fn proc_sockets() -> Option<HashMap<u64, u16>> {
    let mut sockets = HashMap::new();
    let mut read = false;
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        // An IPv4-only or IPv6-less kernel still has the other table.
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        read = true;
        for (inode, port) in parse_proc_net(&text) {
            sockets.insert(inode, port);
        }
    }
    read.then_some(sockets)
}

/// Reads a `/proc/net/tcp` table: the local address as hex `ADDR:PORT`, the
/// state (hex `0A` is LISTEN) and the socket's inode.
fn parse_proc_net(text: &str) -> Vec<(u64, u16)> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (Some(local), Some(state), Some(inode)) = (fields.get(1), fields.get(3), fields.get(9))
        else {
            continue;
        };
        if *state != "0A" {
            continue;
        }
        let Some((_, port)) = local.rsplit_once(':') else {
            continue;
        };
        let (Ok(port), Ok(inode)) = (u16::from_str_radix(port, 16), inode.parse::<u64>()) else {
            continue;
        };
        out.push((inode, port));
    }
    out
}

/// The process's working directory, as the kernel resolved it.
fn cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .map(unsuffix)
}

/// Reads `lsof` for listening TCP sockets; `None` when it could not run.
fn lsof_listeners() -> Option<Listening> {
    use std::process::{Command, Stdio};
    let out = Command::new("lsof")
        // No name lookups, no port names, no warnings, one field per line:
        // pid, command, name (the socket's address and port).
        .args(["-n", "-P", "-w", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // As with a directory listing, lsof exits 1 when it could only finish in
    // part; what it did see is on stdout.
    if out.status.code().unwrap_or(-1) > 1 {
        return None;
    }
    let mut listeners = parse_lsof_listeners(&String::from_utf8_lossy(&out.stdout));
    for listener in &mut listeners {
        listener.dir = lsof_cwd(listener.pid);
    }
    let mut ports: Vec<u16> = listeners.iter().map(|l| l.port).collect();
    ports.sort_unstable();
    ports.dedup();
    Some(Listening {
        listeners,
        ports,
        // lsof lists only the processes it may read, without saying how many
        // it skipped.
        unattributed: None,
        reading: "lsof",
    })
}

/// Reads `lsof -F pcn` over listening sockets: `p<pid>`, `c<command>` and one
/// `n<addr>:<port>` per socket.
fn parse_lsof_listeners(text: &str) -> Vec<Listener> {
    let mut listeners: Vec<Listener> = Vec::new();
    let mut pid: Option<u32> = None;
    let mut command = String::new();
    for line in text.lines() {
        let Some((tag, value)) = line.split_at_checked(1) else {
            continue;
        };
        match tag {
            "p" => {
                pid = value.trim().parse::<u32>().ok();
                command.clear();
            }
            "c" => command = shorten(value),
            "n" => {
                if let (Some(pid), Some(port)) = (pid, port_of(value))
                    && !listeners.iter().any(|l| l.pid == pid && l.port == port)
                {
                    listeners.push(Listener {
                        port,
                        pid,
                        command: command.clone(),
                        dir: None,
                    });
                }
            }
            _ => {}
        }
    }
    listeners.sort_by_key(|l| (l.port, l.pid));
    listeners
}

/// The port at the end of an address `lsof -P` printed: `127.0.0.1:5173`,
/// `*:5173`, `[::1]:5173`.
fn port_of(name: &str) -> Option<u16> {
    let (_, port) = name.rsplit_once(':')?;
    port.trim().parse().ok()
}

/// The working directory `lsof` reports for `pid`, one call per process: a
/// `-d cwd` listing cannot be combined with `-iTCP` in the same run.
fn lsof_cwd(pid: u32) -> Option<PathBuf> {
    use std::process::{Command, Stdio};
    let out = Command::new("lsof")
        .args([
            "-n",
            "-P",
            "-w",
            "-a",
            "-p",
            &pid.to_string(),
            "-d",
            "cwd",
            "-F",
            "n",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix('n').map(PathBuf::from))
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
    // One argument can hold a newline (`python3 -c "…"`, a heredoc), which
    // would break a table row into several.
    let one_line: String = command
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = one_line.trim();
    if text.chars().count() <= MAX {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(MAX).collect();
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

    #[test]
    fn proc_net_names_listening_ports_and_skips_the_rest() {
        // Two LISTEN rows (IPv4 and IPv6), one ESTABLISHED, one header, and a
        // row too short to read.
        let text = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 111 1
   1: 00000000:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 222 1
   2: 0100007F:1F90 0100007F:C001 01 00000000:00000000 00:00000000 00000000  1000        0 333 1
   3: short
";
        let mut found = parse_proc_net(text);
        found.sort_unstable();
        assert_eq!(found, vec![(111, 8080), (222, 3000)], "{found:?}");
    }

    #[test]
    fn lsof_listeners_read_ports_and_the_command_behind_them() {
        let text = "\
p100
cnode
n*:5173
n[::1]:5173
p200
cpython3
n127.0.0.1:3000
p300
";
        let found = parse_lsof_listeners(text);
        assert_eq!(
            found,
            vec![
                Listener {
                    port: 3000,
                    pid: 200,
                    command: "python3".to_owned(),
                    dir: None,
                },
                // The same process listening on IPv4 and IPv6 is one port.
                Listener {
                    port: 5173,
                    pid: 100,
                    command: "node".to_owned(),
                    dir: None,
                },
            ]
        );
    }

    #[test]
    fn a_port_is_read_from_any_address_lsof_prints() {
        assert_eq!(port_of("*:5173"), Some(5173));
        assert_eq!(port_of("127.0.0.1:8080"), Some(8080));
        assert_eq!(port_of("[::1]:3000"), Some(3000));
        assert_eq!(port_of("*:http"), None);
        assert_eq!(port_of("no-port"), None);
    }

    #[test]
    fn a_command_holding_a_newline_stays_on_one_line() {
        let command = shorten("python3 -c\nimport socket\ns.listen(1)");
        assert_eq!(command, "python3 -c import socket s.listen(1)");
    }
}
