//! `graft ports`: the TCP ports graft processes listen on, and which graft
//! each of them belongs to.
//!
//! A dev server is a process with a working directory and a socket, and the
//! working directory says which graft it serves — but only if something looks.
//! Three agents starting `vite` in three grafts get 5173, 5174 and 5175 with no
//! word about who owns what; the port a process fell back to is invisible to
//! `graft ls`, `graft radar` and `git status`. This command answers "is this
//! port mine?" from graft's own output (ADR 0083).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use graft_core::GraftState;
use graft_store::GraftRecord;

use crate::processes::{self, Listener, Scan};
use crate::{Environment, Output};

/// Arguments for `graft ports`.
#[derive(Debug, clap::Args)]
pub(crate) struct PortsArgs {
    /// Print JSON: `{scanner, listening, unattributed, grafts: [{name, path,
    /// reserved_ports, ports: [{port, pid, command}]}], outside: [{port, pid,
    /// command}]}`. `unattributed` is null when the reading cannot tell.
    #[arg(long)]
    json: bool,
    /// Print one port that no process is listening on and no live graft has
    /// reserved, for `PORT="$(graft ports --free)"`. It is a reading of this
    /// moment, not a reservation: no process graft can see holds the port, and
    /// another process may still bind it first.
    #[arg(long)]
    free: bool,
    /// The first port `--free` considers: vite's default, 5173.
    #[arg(
        long,
        value_name = "PORT",
        requires = "free",
        default_value_t = FROM,
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    from: u16,
}

/// Where `--free` starts: vite's default dev port.
const FROM: u16 = 5173;

/// One graft the listing can attribute a port to.
struct Graft {
    name: String,
    path: PathBuf,
    /// Its path with every symlink resolved, for comparing with a process's
    /// working directory; `None` when the directory is gone.
    real: Option<PathBuf>,
    reserved: Vec<u16>,
}

/// Lists the TCP ports graft processes listen on, or names a free one.
pub(crate) fn ports(args: &PortsArgs, env: &Environment) -> anyhow::Result<Output> {
    let ctx = crate::grafts::open(env)?;
    let records = ctx.located.store.grafts()?;
    let listening = match processes::listening() {
        Scan::Looked(listening) => listening,
        // A reading that cannot look must not be read as "no port is held".
        Scan::Unsupported(why) => return Err(unchecked(&why)),
    };
    let grafts = grafts(&ctx, &records);
    let mut out = Output::default();
    if args.free {
        free(args, &grafts, &listening, &mut out)?;
        return Ok(out);
    }
    list(&grafts, &listening, args.json, &mut out);
    Ok(out)
}

/// The grafts that can still own a port, in name order: every graft not
/// pruned, since a landed graft's tree can still have a server running in it.
fn grafts(ctx: &crate::grafts::Ctx, records: &[GraftRecord]) -> Vec<Graft> {
    let mut grafts: Vec<Graft> = records
        .iter()
        .filter(|g| g.state != GraftState::Pruned)
        .map(|g| {
            let path = ctx.dir(g);
            let reserved = ctx
                .located
                .store
                .resources(g.id)
                .map(|resources| {
                    let mut ports: Vec<u16> = resources
                        .iter()
                        .filter(|r| r.kind == graft_store::ResourceKind::Port)
                        .filter_map(|r| r.value.parse().ok())
                        .collect();
                    ports.sort_unstable();
                    ports
                })
                .unwrap_or_default();
            Graft {
                real: path.canonicalize().ok(),
                name: g.name.to_string(),
                path,
                reserved,
            }
        })
        .collect();
    grafts.sort_by(|a, b| a.name.cmp(&b.name));
    grafts
}

/// The graft whose directory holds `dir`, if any.
fn owner<'a>(grafts: &'a [Graft], dir: &Path) -> Option<&'a Graft> {
    grafts
        .iter()
        .filter_map(|g| Some((g, g.real.as_ref()?)))
        .filter(|(_, real)| dir.starts_with(real))
        // A graft's directory is never inside another's, but the longest
        // match is the right answer if one ever is.
        .max_by_key(|(_, real)| real.as_os_str().len())
        .map(|(g, _)| g)
}

/// Where a listener's working directory resolves to, when it can be read.
fn real_dir(listener: &Listener) -> Option<PathBuf> {
    let dir = listener.dir.as_ref()?;
    Some(dir.canonicalize().unwrap_or_else(|_| dir.clone()))
}

/// Prints one row per listening process.
fn list(grafts: &[Graft], listening: &processes::Listening, json: bool, out: &mut Output) {
    let mut rows: Vec<[String; 4]> = vec![[
        "PORT".to_owned(),
        "PID".to_owned(),
        "GRAFT".to_owned(),
        "COMMAND".to_owned(),
    ]];
    let mut per_graft: Vec<(&Graft, Vec<serde_json::Value>)> =
        grafts.iter().map(|g| (g, Vec::new())).collect();
    let mut outside = Vec::new();
    let mut unknown = 0;
    for listener in &listening.listeners {
        let dir = real_dir(listener);
        let owner = dir.as_deref().and_then(|dir| owner(grafts, dir));
        let entry = serde_json::json!({
            "port": listener.port,
            "pid": listener.pid,
            "command": listener.command,
        });
        let name = match owner {
            Some(graft) => {
                if let Some((_, ports)) = per_graft.iter_mut().find(|(g, _)| g.name == graft.name) {
                    ports.push(entry);
                }
                graft.name.clone()
            }
            // A process whose directory could not be read has an unknown
            // owner, which is not the same as no owner.
            None if dir.is_none() => {
                unknown += 1;
                outside.push(entry);
                "?".to_owned()
            }
            None => {
                outside.push(entry);
                "-".to_owned()
            }
        };
        rows.push([
            listener.port.to_string(),
            listener.pid.to_string(),
            name,
            listener.command.clone(),
        ]);
    }
    if let Some(unseen) = listening.unattributed.filter(|n| *n > 0) {
        out.notes.push(format!(
            "{unseen} listening socket(s) belong to processes this reading cannot see; they are counted as held, and the graft behind them is unknown"
        ));
    }
    if unknown > 0 {
        out.notes.push(format!(
            "graft is \"?\" for {unknown} process(es) whose working directory could not be read"
        ));
    }
    if json {
        out.json = Some(serde_json::json!({
            "scanner": listening.reading,
            "listening": listening.ports.len(),
            "unattributed": listening.unattributed,
            "grafts": per_graft
                .iter()
                .map(|(g, ports)| serde_json::json!({
                    "name": g.name,
                    "path": g.path,
                    "reserved_ports": g.reserved,
                    "ports": ports,
                }))
                .collect::<Vec<_>>(),
            "outside": outside,
        }));
        return;
    }
    if rows.len() == 1 {
        let held = listening.ports.len();
        let nothing = if held == 0 {
            "No process graft can see is listening on a TCP port."
        } else {
            "No listening process graft can see belongs to a graft."
        };
        out.stdout = format!("{nothing}\n");
        return;
    }
    let widths: Vec<usize> = (0..4)
        .map(|i| rows.iter().map(|r| r[i].len()).max().unwrap_or(0))
        .collect();
    for row in rows {
        let line = format!(
            "{:>w0$}  {:>w1$}  {:<w2$}  {}",
            row[0],
            row[1],
            row[2],
            row[3],
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2],
        );
        out.stdout.push_str(line.trim_end());
        out.stdout.push('\n');
    }
}

/// Prints the lowest port at or above `--from` that nothing holds.
fn free(
    args: &PortsArgs,
    grafts: &[Graft],
    listening: &processes::Listening,
    out: &mut Output,
) -> anyhow::Result<()> {
    let mut taken: HashSet<u16> = listening.ports.iter().copied().collect();
    let reserved: Vec<u16> = grafts.iter().flat_map(|g| g.reserved.clone()).collect();
    taken.extend(reserved.iter().copied());
    let port = (args.from..=u16::MAX)
        .find(|port| !taken.contains(port))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "no port at or above {} is free of every process graft can see",
                args.from
            )
        })?;
    out.notes.push(format!(
        "chose {port}: no process graft can see is listening on it and no live graft has reserved it. That is a reading of this moment, not a reservation; another process may bind it first",
    ));
    out.stdout = format!("{port}\n");
    if args.json {
        out.json = Some(serde_json::json!({
            "port": port,
            "from": args.from,
            "scanner": listening.reading,
            "listening": listening.ports.len(),
            "unattributed": listening.unattributed,
            "reserved_ports": reserved,
        }));
    }
    Ok(())
}

/// Nothing was read, so no port can be named free.
fn unchecked(why: &str) -> anyhow::Error {
    crate::agent::coded(
        "ports_unreadable",
        format!(
            "ports were not checked: {why}. Nothing was read, so graft will not say a port is free"
        ),
        Some(
            "run `graft ports` where /proc or lsof can be read, or set GRAFT_INUSE_SCANNER=proc|lsof"
                .to_owned(),
        ),
    )
}
