# Architecture

This is a summary of [AGENTS.md](../AGENTS.md) §1–§5. If the two disagree,
AGENTS.md wins; fix this file.

## What Graft is

Graft replaces `git worktree` for parallel agentic work. A worktree gives
every agent a full copy of the working tree and all its derived state, so its
cost grows with repo size times agent count. Graft gives every agent a
**copy-on-write view** of one shared **Root** plus a private **delta** holding
only what that agent changed. Creating, forking and pruning a graft should take
about a second regardless of repo size.

On top of cheap workspaces Graft adds:

- **Blueprints**: a private runtime per graft (ports, databases, volumes,
  `.env`).
- **Radar**: live detection of overlapping edits between live grafts.
- **Integrate**: a queue that rebases, merges structurally, tests and lands
  work into Root.
- **Scheduler**: splits a task along the dependency graph so agents rarely
  collide.
- **Enforcement**: an agent process can only write inside its own graft.

Graft's output is always ordinary git history; CI, code review and GitHub
work unchanged.

**Not goals (for now):** replacing git, hosting or a GUI, Windows support
(the filesystem backend stays behind a trait so ProjFS can be added later),
or a new merge algorithm.

## Vocabulary

| Term | Meaning | Code name |
| --- | --- | --- |
| Root | The main repository: git object store plus Graft's layer cache | `Root` |
| Graft | One agent workspace: base snapshot + private delta + Blueprint + sandbox policy, mounted as a directory | `Graft` |
| Live graft | Mounted, with an open delta | `GraftState::Live` |
| Delta | Files a graft changed relative to its base | `Delta` |
| Op log | Append-only journal of every write, rename and delete in a graft | `OpLog` |
| Blueprint | Declarative environment recipe in `graft.toml` | `Blueprint` |
| Layer | Shared, read-only, content-addressed directory tree | `Layer` |
| Layer cache | Layers keyed by the hash of their inputs | `LayerCache` |
| Prune | Remove a graft and release its references | `graft prune` |
| Integrate | Merge a graft's delta into Root through the queue | `graft integrate` |
| Land | Integrate onto the checked-out branch, commit and push it | `graft land` |
| Bud | Fork a graft in constant time | `graft bud` |
| Ring | Named checkpoint of a graft's delta | `graft ring` |
| Radar | Overlap and conflict view across live grafts | `graft radar` |
| Union | The result of a successful Integrate | `Union` |

User-facing text never calls a graft a "worktree", "sandbox" or "clone".

## Components

```mermaid
flowchart TD
    agents(["Agents<br/>MCP clients"])
    people(["People and scripts"])

    subgraph entry["Entry points"]
        mcp["<b>graft mcp</b><br/>graft-mcp"]
        cli["<b>graft</b><br/>graft-cli"]
    end

    subgraph features["Features"]
        sched["<b>graft-sched</b><br/>plans, claims"]
        integrate["<b>graft-integrate</b><br/>queue, merge, test gate"]
        radar["<b>graft-radar</b><br/>overlaps"]
        blueprint["<b>graft-blueprint</b><br/>graft.toml, runtimes"]
        sandbox["<b>graft-sandbox</b><br/>Landlock, Seatbelt"]
    end

    daemon["<b>graftd</b><br/>graft-daemon<br/>virtual mounts, claims admission"]

    subgraph foundation["Foundation"]
        fs["<b>graft-fs</b><br/>reflink, FUSE and NFS backends"]
        store["<b>graft-store</b><br/>SQLite metadata, blobs, op log"]
        root["<b>graft-root</b><br/>gix object store, layer cache"]
        core["<b>graft-core</b><br/>IDs, errors, $GRAFT_HOME, config"]
    end

    agents -- stdio --> mcp
    mcp -- runs --> cli
    people --> cli
    cli --> sched & integrate & radar & blueprint & sandbox
    cli -- "JSON-RPC over a Unix socket" --> daemon
    features --> foundation
    daemon --> fs
    fs --> store --> root --> core

    classDef ext fill:#ffffff,stroke:#8a8a8f,color:#18181a
    classDef entryCls fill:#b8f28c,stroke:#1f7a3a,color:#0f3d1d
    classDef featureCls fill:#e8e8e6,stroke:#1f7a3a,color:#0e120f
    classDef daemonCls fill:#1f7a3a,stroke:#0f3d1d,color:#ffffff
    classDef baseCls fill:#0f3d1d,stroke:#0f3d1d,color:#ffffff
    class agents,people ext
    class mcp,cli entryCls
    class sched,integrate,radar,blueprint,sandbox featureCls
    class daemon daemonCls
    class fs,store,root,core baseCls
    style entry fill:#f6f6f3,stroke:#c4c6c2
    style features fill:#f6f6f3,stroke:#c4c6c2
    style foundation fill:#f6f6f3,stroke:#c4c6c2
```

A reflink graft is a real working tree; the CLI does everything for it. A
virtual graft is served by graftd over FUSE (Linux) or NFS (macOS) from Root's
object store plus the graft's delta, and every write is journaled in the op
log. Each phase's design is an ADR in [decisions/](decisions/); the state of
every acceptance criterion is in [STATUS.md](STATUS.md).

### Crates

Crates depend downward only: a crate may depend on crates listed above it,
never below.

| Crate | Role |
| --- | --- |
| `graft-core` | IDs (`GraftId`, `RootId`, `BlobHash`), `GraftError`, `$GRAFT_HOME`, config |
| `graft-root` | Git object store access via `gix`; the layer cache |
| `graft-store` | Per-Root SQLite metadata, delta blob store, op log |
| `graft-fs` | `FsBackend` trait; reflink, FUSE and NFS backends; host probing |
| `graft-sandbox` | Process confinement (Landlock + namespaces, Seatbelt) |
| `graft-blueprint` | `graft.toml` parsing: layers, blueprints, sandbox, radar, integrate; templates |
| `graft-radar` | Path and symbol overlaps (tree-sitter) |
| `graft-integrate` | The file merge (line, then Mergiraf) used by integrate and rebase |
| `graft-sched` | Dependency graph, partitioning, plans, claims admission |
| `graft-daemon` | `graftd`: owns virtual mounts, serves IPC, admits writes against claims |
| `graft-mcp` | MCP server: Graft's commands as tools, Radar as resources |
| `graft-cli` | The `graft` binary: every command, including Radar's checks, the integrate queue and `graft mcp` |

`unsafe` is allowed only in `graft-fs` and `graft-sandbox`, where it is denied
at the crate root and allowed per module with a `SAFETY` comment on every
block. Every other crate has `#![forbid(unsafe_code)]`; a test enforces this.

## Tech stack

Rust (edition 2024, toolchain pinned in `rust-toolchain.toml`); `tokio` for
the daemon, IPC and MCP; `clap` for the CLI; `thiserror` in libraries and
`anyhow` in binaries; `tracing` for logs; `gix` for git objects; SQLite via
`rusqlite` (bundled, WAL) for metadata and the op log; `blake3` for content
hashing; `fuser` on Linux; an NFS loopback server on macOS; `FICLONE` /
`clonefile(2)` for reflinks with a copy fallback; Landlock and Seatbelt for
sandboxing; `tree-sitter` for code structure; Mergiraf as an external merge
driver; `serde` + `toml` for config; `rmcp` for MCP.

| Platform | Status |
| --- | --- |
| Linux x86_64 / aarch64 (btrfs, XFS, ext4) | First class |
| macOS 14+ (APFS) | First class from the reflink phase; virtual FS from the macOS backend phase |
| Windows | Out of scope |

## On-disk layout

- `$GRAFT_HOME`: `$GRAFT_HOME` if set (must be absolute), else
  `$XDG_DATA_HOME/graft` or `~/.local/share/graft` on Linux, and
  `~/.graft` on macOS (an existing `~/Library/Application Support/graft`
  is kept; ADR 0037).
- `$GRAFT_HOME/config.toml`: optional user config (see `graft-core`);
  `[git] worktrees = true` registers new grafts as git worktrees of Root
  (ADR 0036).
- `$GRAFT_HOME/roots/<root-id>/` per Root:
  - `graft.db`: SQLite (grafts, op log, claims, queue)
  - `blobs/`: delta blobs by `blake3` hex, sharded by the first two characters
  - `layers/`: the layer cache
  - `mounts/<graft-name>/`: mount points
- A Root ID is derived from the repo's canonical path plus its first commit.

Every persisted structure is documented and versioned in
`docs/on-disk-format.md` (from the Root registry phase on).

## Repository layout

```
crates/         one directory per crate above
tests/e2e/      end-to-end tests driving the `graft` binary (built as the
                `e2e` test target of graft-cli so Cargo provides the binary)
tests/fixtures/ fixture repos, generated by scripts
bench/          end-to-end benchmark harness and results
docs/           STATUS.md, this file, ADRs in decisions/
scripts/        CI and developer helpers
```
