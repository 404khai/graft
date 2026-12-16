# 0077: Prune refuses a graft a process is working in

Status: accepted

## Context

`graft prune` deletes the graft's working tree. A process whose working
directory is in that tree — a `vite` dev server, a `cargo watch`, a `pnpm
test --watch`, a shell someone left there — keeps running with every file it
reads or writes gone. Astrix (ASTR-1) hit this: their crew pruned a graft and
killed the dev server's directory under it. Nothing warned, because prune only
asked whether the *work* was safe (ADR 0060), never whether someone was still
using the tree.

## Options considered

1. **Warn after pruning.** Too late: the tree is already moved aside, and an
   agent driving `graft mcp` reads the result, not a warning it cannot act on.
2. **Stop the processes, then prune.** Prune is not a process manager. Killing
   an agent's build or a person's editor is a bigger intervention than
   refusing and saying what holds the tree.
3. **Look at working directories only.** Misses the cases that matter as much:
   an editor or a language server holding files open, a `vite --root` outside
   its own directory, a program being executed from the tree.
4. **Refuse when a process has its working directory, its executable or an
   open file inside the graft, name them, and leave the existing
   `--discard`/`--force` as the override.** Chosen: same posture as ADR 0060 —
   refuse, name what would be lost, offer the flag.
5. **A lock file the tooling takes.** No portable way to know who holds a
   directory, and every tool would have to cooperate.

## Decision

- Before a graft's tree is marked, moved or unmounted, prune asks the system
  for processes whose **working directory**, **executable** or an **open
  file** is inside it, and refuses with the `graft_in_use` code when it finds
  any, naming pid, command and the path.
- The override is the one prune already has: `--discard` (or `--force`), and
  `force: true` with `confirm: true` over MCP.
- Readings, by platform, in `crates/graft-cli/src/inuse.rs`:
  - **Linux**: `/proc/<pid>/cwd`, `/proc/<pid>/exe` and `/proc/<pid>/fd/*`,
    whose links the kernel resolves, so a path found there is the file.
  - **macOS**: one `lsof -n -P -w -F pcfn` pass, which reports the same kinds
    of path without root, and does not need `unsafe` FFI to libproc in a crate
    that forbids it. `proc_pidinfo` would need `unsafe`, and `lsof` ships with
    every macOS.
  - `GRAFT_INUSE_SCANNER` = `proc`, `lsof` or `off` forces a reading; the
    tests use it to exercise the macOS reading on Linux CI.
- What is not a holder: this `graft` process itself, and `graftd`, which
  serves a virtual graft's mount; its descriptors are the mount, not work in
  it. Neither refusal applies to an adopted graft, whose directory prune
  never deletes (ADR 0051).
- Neither reading is complete: another user's processes are unreadable on
  Linux and unlisted on macOS, and a file mapped without a descriptor is seen
  on macOS (`mem`) but not on Linux. Such processes cannot normally be writing
  in the caller's graft. When a scan cannot look at all — no `/proc`, no
  `lsof`, `GRAFT_INUSE_SCANNER=off` — prune **warns that nothing was checked**
  and still prunes: a warning is not a refusal, and claiming the tree is free
  would be a lie.

## Consequences

- Pruning a graft that a process is using now fails with `graft_in_use`; the
  caller stops the process, or passes `--discard` to lose it on purpose.
- `graft land --prune` and `graft integrate --prune` land the work first and
  take `--discard`'s path without asking, as they already do for ADR 0060.
- A graft nothing holds prunes exactly as before, with no extra output, at a
  cost of one `/proc` walk (about 50 ms on a machine with 300 processes).
- A person pruning the graft their own shell is standing in is refused too,
  and told so: that shell's next command would land in a deleted directory.
