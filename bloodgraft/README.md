# bloodgraft — Graft 0.5.0 in Blood

The owner asked: **is bloodgraft 1:1 parity with graft 0.5.0, in Blood — and
if not, keep going.** This README is the live answer: what is ported, what is
verified against the Rust binary, the benchmarks, and what is still missing.

Branch `bloodgraft`, off `main` at graft **0.5.0**. Never merged, no PR.

Final head: `bloodgraft` at `79f3670` (all seams merged; base now includes main's `b91ef42` `fix(integrate): honour merge=union attributes when landing`; this README pass is docs-only on top).

| | |
| --- | --- |
| Blood toolchain | 0.0.23 (`~/.blood/bin/blood`) |
| On-disk format | 26 / schema v14 (same SQLite migrations, same git layout) |
| Parity verdict | **47/47 parity steps pass, 0 gap, 0 fail** (three consecutive runs on `507a9c3`); `blood test` 79/79; MCP 36/36 tools; `parity_virtual.sh` 7/7; `conformance.sh` 12/12; `crash.sh` 4/4; `sched_parity.sh` 10/10. Honest limits and benchmark losses are listed under "What is left". |

Everything below is reproducible: `bloodgraft/parity.sh` (behaviour vs the
Rust binary), `bloodgraft/bench_cli.sh` (CLI medians), `bloodgraft/measure.sh`
(symbol scan). Raw CSVs are in `bloodgraft/results/`.

## Status table

State is honest: **done** = ported and parity-checked, **partial** = ported
with a named gap, **todo** = not started, **blocked** = cannot be done in
Blood as it stands (no such item yet).

| # | Phase | State | Parity check | Benchmark |
| --- | --- | --- | --- | --- |
| 1 | graft-core: IDs, hex, `$GRAFT_HOME`, config.toml, names, errors | partial — RootId/GraftId/BlobHash formulas and validation done; config parses the documented tables but rejects unknown keys is TODO | RootId byte-identical to Rust on the same repo (`parity.sh`) | — |
| 2 | graft-store: SQLite schema v14, migrations 1..14, WAL | done — imports the exact 14 migrations; reads Rust DBs and Rust reads its DBs | cross-read test both directions (see below) | — |
| 3 | graft-root: git object access (loose + pack, ofs/ref delta), refs, commit/tree | partial — read path done (loose + pack v2, delta chains, refs, packed-refs, `~`); writes loose objects + pin refs; no commit creation yet | packed commit/tree reads verified on `tree-10k` (`git_tests.blood`) | — |
| 4 | graft-root: reflink backend, `new`, checkout, git index | done for `new` on ext4 copy fallback; FICLONE attempted via ioctl, falls back to copy with one warning; writes a valid `.git` + index (`git status` agrees with `graft status`) | `new` exit code, RootId, tree, `git status` in graft | table below |
| 5 | graft-cli: `init`, `root`, `forget`, `new`, `ls`, `path`, `status`, `diff`, `prune`, `adopt`, `exec`, `log`, `doctor`, `radar`, `materialize --branch`, `claim`, `claims`, `queue`, `stats`, `telemetry`, `fsck`, `gc`, `env` | partial — these 23 verbs exist; JSON shapes are a subset of Rust's; `ls` disk/saves columns not measured (printed `-`); `doctor` does not probe real fs type; `materialize` has no `--dir`, `import`, `ref` integration, or author/trailer flags yet | `parity.sh`: 15/15 checks pass (includes materialize branch tree + subject, claim/claims) | table below |
| 6 | graft-cli remaining verbs (`ref`, `compare`, `materialize`, `import`, `bud`, `ring`, `rewind`, `plan`, `claim`, `claims`, `ports`, `run`, `integrate`, `land`, `queue`, `rebase`, `reopen`, `trust`, `gc`, `daemon`, `mcp`, `stats`, `telemetry`, `fsck`, `env`, `blueprints`) | partial — cli-rest seam: `materialize` (--dir, -m/-F, --trailer, --no-graft-trailer, --author, --parent, --append, --push [REMOTE], --dry-run), `import` (--dir/--branch), `ring`/`rewind` for reflink grafts (git snapshots), `ports` (--free/--from), `env`, `claim`/`claims` (refused admissions), `fsck --quick/--json`, `telemetry` CLI face (status/on/off/show; `send` refuses, sender is another seam), `plan` for an empty code graph (exact on tree-10k), `reopen`, `bud` refusal; `ls`/`status`/`radar`/`trust`/`gc` JSON shapes closed to key-for-key parity; `ref`/`compare` wired and refuse clearly until the daemon/FUSE seam; `run` refuses until the sandbox seam (`graft shell`/`blueprints` are not CLI verbs in 0.5.0: `shell` is a graft.toml key, `blueprints` is the [blueprint] parser used by env) | `parity.sh` cli-rest section: 22/22 exit codes and 15/15 JSON key shapes match on tree-10k; tests seam harness: every verb in this seam passes except `run` (gap) | table below |
| 7 | graft-radar: symbol scan (`rs`/`ts`/`tsx`/`py`/`go`) + overlaps | done for the scan/liblice slice (see REPORT.md, spike); `graft radar` CLI ported for path/symbol overlap with a simplified output (no hunks detail, no behaviour checks) | scan + overlaps outputs byte-identical to Rust; `radar` exit code + overlap set matched | table below + REPORT.md |
| 8 | graft-fs virtual backends: FUSE (Linux), NFS (macOS), delta write path, op log | partial — Linux FUSE backend (`src/fuse.blood`, `src/fuse_helper.c`): /dev/fuse protocol server (`fuse new/mount/status/unmount/serve`), git-object + layer overlay reads, per-graft delta with fsync op-log journaling, `.git` materialisation, xattr refusal (ENOTSUP), EROFS, `graft_in_use`, lazy unmount, staged-write crash recovery. Virtual-mount seam: `graft new --backend fuse` (records, pins and mounts through graftd), `graft ref [REV]` (read-only ref graft keyed by its commit, cached layers, mounted), `graft compare` with the five verdicts, `graft radar --watch`. NFSv3 backend (`nfs.blood`, `nfs_view.blood`): XDR, MOUNT/portmap on TCP 127.0.0.1, 500 ms idle journal, `load_delta` on remount, background `.git` with JUKEBOX, AppleDouble refusal; `graft nfs`/`nfs-unmount`, `new --backend nfs`. NFS tested on Linux over the kernel client (real git commit inside the mount); macOS `mount_nfs` and JUKEBOX under a real macOS client NOT exercised | FUSE: 21/21 Blood tests incl. a real mount read/write/rename/unlink/statfs; NFS: 16 tests + `nfs_loopback_check.sh` | `results/fuse.csv`, `results/nfs.csv` (see loss below) |
| 9 | graft-sched: plan/claims/admissions | done — `sched.blood`: dependency graph (imports + symbol-use weights for rs/ts/tsx/py/go), Louvain + Leiden communities, seeds and unresolved spans, hub contract node and deps, node names, plan id, `plan --json`/text/`--apply`, plan claims (with `plan_order`); claims CLI prints the real node index; admissions stays the existing table (write refusal path is the FUSE/NFS backend) | `sched_parity.sh`: 10/10 (Rust vs Blood `plan --json` and text, `--apply` and claims on a multi-language fixture, a contract/hub deps fixture, radar-10k, tree-10k) | `plan --json` medians (5 runs, `results/sched.csv`): radar-10k 352 ms vs Rust 2.54 s; rust-219 10.8 ms vs 60.1 ms; tree-10k 42.5 ms vs 14.5 ms |
| 10 | graft-sandbox: Landlock / Seatbelt | done for Linux: `graft run` with Landlock (5.13+, refuse when absent) and `graft __confine`; Seatbelt profile + `sandbox-exec` wrapper written for macOS but not exercised here (see below) | `parity_sandbox.sh`: same run confinement, exit codes and Landlock refusal text | `results/sandbox.csv` |
| 11 | graft-blueprint: layers (`[[layer]]`, layer cache, trust) | done for layers — `[[layer]]` parsing/validation, content-keyed cache, build once and reuse, reflink-or-copy sharing, `.git/info/exclude`, `[shell] program`, `graft trust`, `graft gc` (never removes referenced layers); lock held by in-process registry + OS flock (ADR 0092) | layer key and 242-file layer tree byte-identical to Rust on the `rust` fixture; build-once/reuse, unsafe-path, tracked-path, failing-build and gc parity checked | table below |
| 12 | graft-mcp: 36 tools + radar resources (ADR 0019/0088/0089) | done for the surface — stdio JSON-RPC server with the exact tools/list snapshot and `graft://radar` resources; all 36 tools run the Blood CLI (`ref` and `compare` unblocked by the virtual-mount seam); `mcp_escape` no longer crashes on a UTF-8 `→`; `resources/subscribe` emits `notifications/resources/updated` from a detached radar watcher | initialize/tools/list/resources and list/path/status/diff/init/new/prune match Rust on the same fixture; fsck, stats, claims, claim, queue, trust, gc, env, materialize, integrate, land, rebase, ports, ring, rewind, import, reopen, plan match on shape/code (materialize and integrate JSON bodies remain subsets) | `results/mcp.csv` (`mcp_bench.py`) |
| 13 | graft-daemon: graftd IPC, stats, mount lifecycle, `graft doctor` real probes | done on Linux — graftd (`build/graftd`), JSON-RPC socket, `graft daemon status/stop`, `graft stats`, version ping, log path (`run/graftd.log`), real doctor probes (fs type, reflink, FUSE/NFS, sandbox, schema, space, deps); IPC `mount`/`unmount`/`prune` drive the FUSE server on Linux (NFS wired for macOS via the `graft nfs` server, not exercised on macOS), remount live grafts on start and unmount them on shutdown; wrong-platform and non-virtual mounts refused with Rust 0.5.0's exact messages | daemon/doctor parity vs Rust 0.5.0 on the `rust` fixture (see below); mount/unmount/prune/mounts responses identical to Rust across 13 requests | `results/daemon.csv` |
| 14 | graft-integrate: queue, rebase, merge, test gate, land, landing bay | partial — `integrate`, `queue`, `rebase`, `land`, landing bay at `integrate/landing-bay`, Mergiraf/resolver/conflict verdicts, delete/modify, push rejection; gate from graft.toml runs (trust from the layers seam exists); gaps: `gh pr create` not invoked, radar overlap warnings missing, staging without the ctime sweep, `reopen` not ported | Rust-vs-Blood runs: different files land, same hunk conflicts, failing gate keeps graft live, dry-run, delete/modify, history+gate-edit landing match | integrate 4 grafts: tree-10k Rust 2.86 s / Blood 5.12 s; tree-100k Rust 11.04 s / Blood 29.51 s (`results/integrate.csv`) |
| 15 | telemetry (opt-in), crash reports, doctor `--report` | partial — telemetry consent/queue/show/send (HTTP loopback + HTTPS via curl), event recording after public commands, config endpoint, env overrides; `doctor --report`/`--report-to` redacted JSON bundle (ADR 0030); crash files are listed when present but no panic hook writes them | `parity_sandbox.sh`: telemetry text/JSON byte-identical, event payload match, bundle key set identical | — |
| 16 | Property tests (op-log replay) + backend conformance suite | done for the harness — `props_tests.blood` ports overlay-vs-filesystem and op-log replay (300 cases each, `blood test` 79/79); `conformance.sh` runs the 12 backend checks against reflink/fuse/nfs servers (reflink: 12/12 after the conformance seam (mode-only changes visible, prune removes read-only trees and unmounts live fuse grafts), chmod mode not in delta and prune leaves read-only subtree); `crash.sh` SIGKILLs graftd mid-write and reopens the store; `parity.sh` now runs every 0.5.0 CLI verb and compares exit/JSON shape/files | `./bloodgraft/parity.sh` (47 steps: 40 pass, 0 gap, 5 verb failures), `./bloodgraft/parity_virtual.sh` (7/7), `./bloodgraft/conformance.sh`, `./bloodgraft/crash.sh` | — |

Not in this table yet but required for 1:1: `graft env`, `graft shell`,
`graft help` text, `--version` parity (done), JSON shapes for every verb,
the `written-by` sidecar (written by `init`; not yet compared), copy-warning
"once per Root and reason" (`copy-fallback` sidecar not written yet).

## Command parity (what runs today)

`bloodgraft/build/bloodgraft <verb>` supports:

`--version`, `--help`, `doctor`, `init`, `root [--json]`, `forget`,
`new [--from REF] [--backend reflink] [--json]`, `ls [--json] [--disk]`,
`path`, `status [--json]`, `diff [--stat]`, `prune [--force|--discard] [--dry-run]`,
`adopt [--name]`, `exec -- cmd...`, `run <name> [--cwd DIR] [--write PATH]... [--dev-caches] [-- cmd...]`, `log`, `radar [--json]`,
`materialize <name> --branch <branch> [--append] [--parent REV] [-m MSG] [--push] [--dry-run] [--json]`,
`claim <name> <path>... [--json]`, `claims [--json]`, `queue [--json]`, `stats [--json]`,
`telemetry [status|on|off|show|send] [--json]`, `doctor [--json] [--report] [--report-to FILE] [--no-space]`, `fsck`, `gc [--dry-run]`, `env <name>`,
`daemon status|stop`, `integrate`, `land`, `queue`, `rebase`, `trust`,
`nfs <name>`, `nfs-unmount <name>`, `fuse new|mount|status|unmount|serve`,
`run <name> -- cmd...`, `__confine`, `doctor --report`, `mcp`,
plus the scanner verbs used by the benchmark (`dump`, `scan`, `defslist`, `overlaps`).

`prune` preserves work that is already on a Root branch (as `materialize --branch`
leaves it), matching Rust: a graft whose changed files all match a branch is
removed without `--force`; an unmaterialized edit still refuses (`work_would_be_lost`).

### Daemon and doctor parity (branch `bloodgraft-daemon`)

Same fixture (`bench/graft-bench` `rust`) and same Rust 0.5.0 binary: RPC
request/response bytes, `daemon status`, `stats`, `stats --json`, `daemon stop`
and `doctor` text/JSON shapes match (modulo PID, uptime, RSS and the SQLite
database bytes). Doctor text/JSON diff is empty after normalizing measured
sizes; `graftd` `ping`, `stats`, `mounts`, `gc`, `sync`, `unmount`, invalid
params/graft name, unsupported method and `shutdown` responses match the Rust
daemon; a reflink graft mount is refused with the same message. Benchmarks
(medians of 5 runs, `bloodgraft/results/daemon.csv`): doctor 3.41 ms vs 13.88
ms, daemon status 1.32 ms vs 4.46 ms, stats 1.32 ms vs 2.43 ms, daemon stop
21.79 ms vs 24.62 ms. The only known JSON text difference is the parse-error
message for malformed JSON (`invalid JSON` vs serde's location text; same
code -32700).

### Daemon mounts (branch `bloodgraft-daemon-mount`)

`graftd` now serves the virtual mount lifecycle instead of refusing it. An IPC
`mount` starts the FUSE server on Linux (the same `graft fuse mount` path the
CLI uses), records it in `mounts` and `stats`, and `unmount`/`prune` detach it
(lazily if busy); `prune` also removes the mount point, `grafts/<id>` staging
directory, delta rows and unreferenced blobs. Live virtual grafts are
remounted when the daemon starts and unmounted when it stops. An NFS graft is
started through the `graft nfs` server on a host with `mount_nfs`; on Linux
both daemon and Rust refuse it with the same message, as does a non-virtual
backend. Parity on the same fixture (Rust 0.5.0 vs Blood, 13 requests:
`mount`, `mounts`, `unmount`, `prune`, missing graft/root, reflink refusal):
all 13 responses byte-identical after normalising the Root ID.
Reproduce: `./bloodgraft/daemon_mount_e2e.sh` (start -> IPC mount -> write ->
status -> unmount -> remount -> prune -> restart remount -> shutdown unmount).

### Sandbox, telemetry and doctor `--report` (branch `bloodgraft/sandbox`)

`graft run` applies Landlock (ABI probed from the kernel; write rights
trimmed to the running ABI, partial-ABI warning like Rust) through the hidden
`__confine` helper, starting the command with the graft, its temp dir and
any `--write`/`--dev-caches` paths writable. When Landlock is absent or
disabled the same refusal text as Rust is printed and the exit code is 1.
Seatbelt (`sandbox-exec` profile generation) is ported for macOS and built
on Linux, but a macOS run was not exercised on this machine.

Opt-in telemetry records one event per finished public command (never
`telemetry`, `mcp` or `exec`): `arch`, `code`, `command`, `day`, `duration`,
`ok`, `os`, `v`, `version`, `via`. `[telemetry] endpoint`, `GRAFT_TELEMETRY`
and `DO_NOT_TRACK` behave as in Rust; queue, consent, `show`, `send` and the
detached sender follow `crates/graft-cli/telemetry.rs`. `graft doctor
--report` writes the ADR 0030 bundle (build, doctor fields, GRAFT_*
variables, redacted config, roots with schema/integrity/graft counts,
graftd status/stats/log tail, crash files) to
`$GRAFT_HOME/reports/report-<ms>.json` or `--report-to`.

Parity (`./bloodgraft/parity_sandbox.sh`, 17/17): telemetry `status`/`on`/
`off`/`--json` text byte-identical; the recorded event payload matches
(modulo day/time); the doctor JSON and bundle key sets are identical
(38 paths); `graft run` denies outside writes with the same exit code,
allows `--write`, and refuses an outside `--cwd`; the Landlock refusal text
matches the Rust source.

Benchmark (`./bloodgraft/bench_sandbox.sh`, `results/sandbox.csv`, small
fixture, `graft run <graft> -- true`, 15 runs): Rust median 10.14 ms
(spread 39.3%) vs Blood median 15.52 ms (spread 60.0%) — Blood pays ~5 ms
for the extra `env` wrapper around the confined helper.

### Scheduler plan (branch `bloodgraft-sched`)

`graft plan` now builds the same symbol graph as `crates/graft-sched`
(`graph.rs`, `analyze.rs`, `community.rs`, `plan.rs`) from the Blood
tokenizer/scanner instead of tree-sitter: per-language imports resolved to
files (`mod`/`use`, relative Python and TypeScript specifiers, Go module
packages), edge weight 1 + uses of the imported file's symbol leaves, Louvain
modularity with Leiden connectivity refinement, hub detection (imported by >= 3
files and >= 1/5 of connected files), contract node first, import and contract
dependencies, topological order, the same `node_name` slugs and suffixes, the
same blake3-derived plan id (`graft plan v1`), and the same `--json` shape and
`unresolved` list. `--apply` creates ready grafts and records each claim with
the plan id and node order (claims text/JSON now report the actual node).

Also fixed while verifying plan on packed repos: `apply_delta` in `git.blood`
advanced its position twice past the delta header varints (read_varint already
updates `pos`), so any packed delta blob failed to read; every source file in a
packed fixture was affected. With that fixed, `plan` reads packed trees at full
parity. Note: like the radar scanner, the analyzer is a byte scanner, not
tree-sitter, so a token that tree-sitter would not count inside an edge-case
construct (JavaScript regex literals, f-strings with expressions) can differ;
imports, identifiers in comments/strings and weights were byte-identical on the
fixtures in `sched_parity.sh`.

Parity: `./bloodgraft/sched_parity.sh` (10/10) on multi-language, contract/hub,
radar-10k and tree-10k fixtures, including `--apply` and `claims` text.
Benchmarks (medians of 5 runs, `results/sched.csv`): radar-10k `plan --json`
352 ms vs Rust 2.54 s (7.2x), rust-219 10.8 ms vs 60.1 ms (5.5x), tree-10k
(empty code graph) 42.5 ms vs 14.5 ms (Blood pays CLI start-up on an empty
graph). Shared files touched: `src/main.blood` (plan dispatch line),
`src/cli.blood` (`--quiet` for internal `new`), `src/store.blood` (claim
`plan_order`), `src/cli_rest.blood` (claims node index from `plan_order`),
`src/git.blood` (delta header position fix).

### Verified with the Rust binary (`./bloodgraft/parity.sh`)

Same fixture at the same path, Rust `graft 0.5.0` vs Blood `bloodgraft`:

| Check | Result |
| --- | --- |
| exit codes: `init`, `new`, `status`, `diff`, `radar`, `prune`, `prune --force`, `ls` | identical (8/8) |
| `RootId` for the same repository | identical |
| `first_commit` | identical |
| `diff` output bytes | byte-identical |
| `diff --stat` totals | identical |
| `status --json`: name, state, base, changes[] | identical |
| `prune` on a dirty graft | both refuse, exit 1 |
| `prune` after `materialize --branch` | both do not refuse (work preserved on the branch) |
| `materialize --branch`: commit tree sha and subject | identical |
| `claim`/`claims --json` | identical claim set and exit codes |
| cross-read: Blood CLI on a Rust-created Root/graft (`root`, `ls`, `diff`) | works |
| cross-read: Rust CLI on a Blood-created Root/graft (`root`, `ls`, `status`, `diff`) | works |
| `git status --short` inside a Blood-created graft | matches `graft status` |
| layer key and layer directory (Rust vs Blood, same repo) | identical; second graft reuses the first graft's layer |
| untrusted layer refusal, `graft trust` approval, tracked-layer refusal, failing build | same exit codes and refusal text; nothing created |

### cli-rest seam (`bloodgraft-cli-rest`)

Ported on this branch, verified against the Rust 0.5.0 binary on the same
`tree-10k` fixture (`bloodgraft/parity.sh`): materialize (`--dir`, commit
flags, `--parent`, `--append`, `--push`, `--dry-run`, `--json`), import
(`--dir`, `--branch`), ring/rewind (reflink git snapshots under
`refs/worktree/graft/rings/`), ports (`--json`, `--free`, `--from`), env,
claim/claims including refused admissions, fsck (`--quick`, `--json`),
telemetry status/on/off/show, plan on a repo with no code files (the plan id is
`blake3_derive_key("graft plan v1", head, task)`, matching Rust), and reopen.
`ref` and `compare` parse and resolve their arguments but refuse until the
daemon/FUSE seam can mount a read-only graft; `run` refuses until the sandbox
seam (Landlock/Seatbelt) lands; `bud` on a virtual graft refuses until the
daemon mount lands; telemetry `send` refuses until the telemetry sender lands.
The JSON shapes of `ls`, `status`, `radar`, `trust` and `gc` were extended to
match Rust key-for-key.

Raw data: `bloodgraft/results/cli_rest.csv` (`./bloodgraft/bench_cli_rest.sh`,
medians of 3 runs on the `tree-10k` fixture, same machine as above).

| op | Rust median (spread) | Blood median (spread) | ratio |
| --- | --- | --- | --- |
| ring | 0.860 s (33%) | 0.670 s (10%) | 0.78x |
| ring --list | 0.090 s (11%) | 0.100 s (0%) | 1.11x |
| materialize --branch --json | 0.120 s (33%) | 0.480 s (19%) | 4.00x |
| import --branch --json | 1.180 s (31%) | 1.800 s (6%) | 1.53x |
| plan --json | 0.020 s (50%) | 0.070 s (0%) | 3.50x |
| ports --json | 0.010 s (100%) | 0.010 s (0%) | 1.00x |
| fsck --json | 0.000 s (0%) | 0.010 s (100%) | — |

## Benchmarks

Machine: Linux x86_64, Ubuntu 24.04, 2 vCPU, 8 GiB RAM, ext4 (no reflink),
rustc 1.99.0, Blood 0.0.23. Medians of 3 runs, spread = (max-min)/median.

### CLI operations (Rust vs Blood, same fixtures)

Raw data: `bloodgraft/results/cli.csv` (`./bloodgraft/bench_cli.sh`).

**Fixture `rust` (24 files, Rust project)**

| op | Rust median | Blood median |
| --- | --- | --- |
| init | 0.020 s | 0.060 s |
| new | 0.030 s | 0.040 s |
| status | 0.010 s | 0.020 s |
| diff | 0.010 s | 0.010 s |
| radar | 0.030 s | 0.010 s |
| prune | 0.010 s | 0.020 s |

**Fixture `tree-10k` (10,000 files, 67 MiB)**

| op | Rust median (spread) | Blood median (spread) | ratio |
| --- | --- | --- | --- |
| init | 0.030 s (133%) | 0.090 s (33%) | 3.0x slower |
| new | 0.240 s (12%) | 1.310 s (5%) | 5.5x slower |
| status | 0.110 s (9%) | 0.220 s (18%) | 2.0x slower |
| diff | 0.050 s (0%) | 0.260 s (19%) | 5.2x slower |
| radar | 0.220 s (14%) | 0.430 s (14%) | 2.0x slower |
| prune | 0.010 s (0%) | 0.390 s (10%) | 39x slower |

Notes on the losses: `new` on ext4 copies every file (Rust also copies);
Blood's copy goes through `std.sys.Fs.copy_file` one file at a time and opens
each file again to clear the mode — no directory batches. `prune` in Blood
deletes the tree synchronously in-process, while Rust renames it aside and
deletes it in a detached `graft __empty-trash`; the Rust number is not
comparable for *total* deletion, only for return time. These are the next
performance targets.

**Layer fixture `rust` (24 crates, 242-file layer; `results/layers.csv`)**

| op | Rust median (spread) | Blood median (spread) | ratio |
| --- | --- | --- | --- |
| new (first, builds layer) | 0.0745 s (17.7%) | 0.1423 s (13.3%) | 1.9x slower |
| new (second, reuses layer) | 0.0502 s (13.7%) | 0.1159 s (3.0%) | 2.3x slower |

The layer key and the layer directory are byte-identical to the Rust
binary. The Blood double copy is the same per-file clone path as the
`new` table above.

**FUSE backend, `tree-10k` (`results/fuse.csv`)** — losses, prominently:

| op | Rust | Blood FUSE | ratio |
| --- | --- | --- | --- |
| new | 0.035 s | 0.243 s | 6.9x slower |
| 10k reads | 0.907 s | 1.063 s | 1.17x slower |
| 10k writes | 5.168 s | 53.1 s | **10.3x slower** |

The write loss is a per-operation journal transaction/fsync in the SQLite
delta store (one commit per write). It is a correctness-preserving cost,
not a correctness gap; batching would need care with the durability rule.

**Scheduler (`results/sched.csv`)**

| fixture | Rust `plan --json` | Blood `plan --json` | speedup |
| --- | --- | --- | --- |
| radar-10k | 2.54 s | 352 ms | 7.2x faster |
| rust-219 | 60.1 ms | 10.8 ms | 5.5x faster |
| tree-10k (empty graph) | 14.5 ms | 42.5 ms | 2.9x slower |

The sched seam also fixed `apply_delta` in `src/git.blood`, which skipped a
varint twice so 8,651 of 10,000 packed source blobs failed to read.

**Virtual-mount seam (`results/virtual.csv`)**

| op | Rust median | Blood median | ratio |
| --- | --- | --- | --- |
| new --backend fuse | 18.3 ms | 29.4 ms | 1.6x slower |
| ref create | 5.2 ms | 8.8 ms | 1.7x slower |
| ref reuse | 5.1 ms | 8.5 ms | 1.7x slower |
| compare | 33.3 ms | 41.4 ms | 1.24x slower |

**Fixture `small` (NFS backend, Linux loopback; `results/nfs.csv`)**

The Rust NFS backend is compiled for macOS only in this checkout, so the
Rust baseline is the ext4 copy-fallback reflink backend on the same fixture.

| op | Rust median (spread) | Blood NFS median (spread) | note |
| --- | --- | --- | --- |
| new | 490 ms (3.7%) | 17 ms (41.2%) | virtual: metadata only |
| mount | — | 69 ms (10.1%) | |
| ls through mount | 6 ms (50.0%) | 8 ms (12.5%) | loss |
| write through mount | 6 ms (33.3%) | 9 ms (11.1%) | loss |
| unmount | — | 271 ms (2.2%) | |
| prune | 18 ms (55.6%) | — | not measured on Blood side |

### Radar symbol scan (from the spike, `bloodgraft/REPORT.md`)

Raw data: `bloodgraft/results/scan.csv`, `overlaps.csv`, `radar.csv`.

| fixture | Rust scan | Blood scan | speedup | output |
| --- | --- | --- | --- | --- |
| radar-10k | 2.84 s | 0.31 s | 9.2x | byte-identical |
| radar-100k | 28.46 s | 3.27 s | 8.7x | byte-identical |

| fixture | Rust overlaps | Blood overlaps | speedup | output |
| --- | --- | --- | --- | --- |
| radar-10k | 5.51 s | 0.61 s | 9.0x | byte-identical |
| radar-100k | 60.48 s | 5.87 s | 10.3x | byte-identical |

The full `graft radar` end-to-end numbers (Rust 7.8 s / 107 s on those
fixtures) are in `REPORT.md`; the stock `tree-100k` end-to-end run OOMs on
this box and is recorded there as a non-result.

## Differences from Rust

- **Parser**: Blood uses a native byte scanner for the five languages
  (`scan.blood`, `rust.blood`, `ts.blood`, `py.blood`, `go.blood`) instead of
  tree-sitter. Definitions on the generated corpus and on all 10,000
  `radar-10k` files are identical; the `None`-on-parse-error rule is a
  delimiter/string balance check, not tree-sitter error recovery, so a
  syntactically invalid but balanced file can parse instead of returning
  `None`. No `.bstb` tree-sitter route exists in Blood (see REPORT.md).
- **`ls` disk/saves columns**: printed as `-`; Blood does not yet sum
  `st_blocks` for unshared bytes, so `--disk` and `saves_percent` are not
  computed.
- **`materialize --push`**: runs `git push origin <branch>` from Root via
  `Process`; no push-rejected/push-failed reconciliation logic beyond the
  refusal code, and no `--message-file`/`--author`/`--trailer` options.
- **`fsck`**: checks that each reflink graft's working tree exists and
  reports op/blob counts from the schema; it does not re-hash blobs or
  replay op logs yet (there are no delta writers yet).
- **`gc`**: sweeps unreferenced blobs on disk by `delta`/`ring_delta`
  references and counts unused layers; it does not delete layer directories
  or hold layer locks yet.
- **`doctor`**: prints a fixed platform report (no real filesystem-type
  probe or FUSE/NFS availability check yet).
- **`diff` algorithm**: line LCS (prefix/suffix trimmed, whole-block fallback
  over 4M cells) rather than gix's algorithm. Byte-identical on the parity
  fixture; may differ on complex reorderings.
- **`radar` CLI**: path/symbol overlaps only; Rust's hunk detail, `--forecast`,
  `--check`, `--watch` and behaviour checks are not ported.
- **JSON shapes**: `root/status/ls/new` JSON are subsets of Rust's fields
  (no `ahead`, `published_on`, `default_branch`, `disk_bytes`, etc.).
- **Layers**: the layer slice is ported (parse, key, build once, cache,
  share, trust, gc, lock held twice over, ADR 0092). Only `[[layer]]` and
  `[shell] program` are parsed here; the blueprint, sandbox, radar and
  integrate tables and the virtual-graft layer path are still TODO. Two
  `LayerCache` values created separately in one process do not share the
  registry (the CLI uses one cache per command); the OS lock still covers
  them on local filesystems. The copy-fallback warning is the general
  checkout warning rather than Rust's per-layer line.
- **`graft prune`**: removes synchronously rather than renaming aside and
  deleting in the background; no `graft __empty-trash`.
- **No `written-by` on `.git`-side paths**: only `written-by` in the Root
  dir is written by `init`; `copy-fallback` is not maintained.
- **Paths**: non-UTF-8 paths are not supported in the Blood path helpers
  (stored as UTF-8 text); Rust stores raw bytes.

## Parity harness (all 39 CLI verbs)

`./bloodgraft/parity.sh` runs every 0.5.0 verb on an identical fixture at the
same path against both binaries and compares exit codes, JSON key sets and
leftover files. Latest run: **47 steps, 47 pass, 0 gap, 0 fail** (parity-homes
seam: prune now retires a graft's tree to `mounts/.trash-<id>` and deletes it
from a detached `__empty-trash`, as ADR 0028 specifies, and the harness waits
for that background delete to settle before snapshotting `$GRAFT_HOME`).
`parity_virtual.sh` 7/7; the final5 seam closed the last five home-sidecar
steps (eager ref git dir, compare cleanup, ref listing, private graft-dir prune,
full `stats --json` ops fields) and three consecutive runs on `507a9c3` report
47/47. The prune `open_store` retry was added so a prune right after a FUSE
unmount no longer races on SQLite busy.

| result | verbs |
| --- | --- |
| clean pass (39) | adopt, bud, claim, claims, compare, daemon, diff, doctor, env, exec, forget, fsck, gc, import, init, integrate, land, log, ls, materialize, mcp, new, path, plan, ports, prune, queue, radar, rebase, ref, reopen, rewind, ring, root, run, stats, status, telemetry, trust |
| gap — unported verb (0) | none |
| fail (0) | none |

The sidecars seam normalised the random `refs/graft/<32hex>` pin ids. Exact
checks that pass: `diff` bytes, RootId, materialize branch refs, final prune
exit.

## How to reproduce

```sh
# toolchain (0.0.23; 0.0.19 fails to link on this box — see REPORT.md)
curl -fsSLO https://github.com/anomalyco/blood/raw/HEAD/tools/install/install.sh
sh install.sh --version 0.0.23
export PATH="$HOME/.blood/bin:$PATH"

# build Blood and Rust binaries
cd bloodgraft && blood load . && blood test && blood build bloodgraft.main -o build/bloodgraft
cd /workspace/graft && cargo build --release -p graft-cli -p graft-bench

# parity against the Rust binary (identical fixture, same path)
./bloodgraft/parity.sh

# CLI benchmarks (writes results/cli.csv)
FIXTURES="rust tree-10k" RUNS=3 ./bloodgraft/bench_cli.sh

# symbol-scan benchmark (writes results/scan.csv, overlaps.csv, radar.csv)
cd bloodgraft && make fixtures-src && ./measure.sh scan
```

Hands-on smoke test:

```sh
cd /tmp && git init demo && cd demo && echo hi > README.md
git add -A && git commit -m init
export GRAFT_HOME=/tmp/demo-home
/workspace/graft/bloodgraft/build/bloodgraft init
/workspace/graft/bloodgraft/build/bloodgraft new auth
echo "pub fn b() -> u8 { 2 }" >> "$(bloodgraft path auth)/src/lib.rs"
```

## What is left (honest open list)

The CLI/MCP surface and the behavioural parity harness are green. What is
still open or unverified:

1. **macOS-only paths not exercised on this Linux host**: Seatbelt
   confinement (`sandbox-exec`), `mount_nfs`, and the NFS JUKEBOX/AppleDouble
   behaviour under a real macOS client. They are ported and build, but no run
   on macOS is recorded here. NFS-on-Linux refusal messages are matched.
2. **Known benchmark losses** (numbers are in the tables above):
   tree-10k `new` 1.31 s vs 0.24, status 0.22 vs 0.11, diff 0.26 vs 0.05,
   radar 0.43 vs 0.22, prune 0.39 vs 0.01; layers first/second `new`
   0.14/0.12 vs 0.07/0.05; integrate tree-10k 5.12 vs 2.86 and tree-100k
   29.51 vs 11.04; FUSE writes 53.1 vs 5.17, `new` 0.243 vs 0.035, reads
   1.063 vs 0.907; NFS mount overhead 69 ms and lazy unmount 271 ms; sandbox
   run 15.5 vs 10.1; materialize 4.0x slower; plan tree-10k 42.5 vs 14.5 ms;
   import 1.53x slower; virtual `new --backend fuse` 29.4 vs 18.3 ms, ref
   8.8 vs 5.2, compare 41.4 vs 33.3. Wins: doctor 3.41 vs 13.88 ms, status
   1.32 vs 4.46, stats 1.32 vs 2.43, radar scan 9.2x/8.7x, plan radar-10k 7.2x,
   rust-219 5.5x, NFS small `new` 17 vs 490 ms, ring 0.67 vs 0.86.
3. **Test breadth is lower than Rust's**: 79 Blood tests plus the harnesses
   above, not a 1:1 port of the Rust workspace unit/integration suite; some
   JSON bodies remain subsets (materialize and integrate).
4. **Smaller known gaps**: no panic hook writing crash files (crash files are
   listed when present); non-UTF-8 paths are stored as UTF-8 text (no raw byte
   path API in `std.sys.Fs`); the native Blood scanner replaces tree-sitter
   (`pkg/tree_sitter` has no `.bstb` extractor); `graft integrate` does not call
   `gh pr create`; `radar` has no `--watch` (the MCP watcher polls).
5. Nothing is blocked on Blood at the moment.

## Running as a seam

- NFSv3 virtual graft over loopback: `graft new <name> --backend nfs`, `graft nfs <name>`, `graft nfs-unmount <name>`; shared files touched: `src/main.blood` (dispatch and std.sys needs) and `src/cli.blood` (backend nfs and delta in status/prune).

### Virtual mount: `new --backend fuse`, `ref`, `compare`, `radar --watch` (branch `bloodgraft-virtual`)

`graft new <name> --backend fuse` now records the graft, pins its base and
asks graftd to mount it (the same daemon `mount` RPC the CLI daemon path
uses); `graft new --backend reflink` is unchanged. `graft ref [REV]` creates
a read-only ref graft keyed by the resolved commit (`kind=ref`, `ref=<rev>`),
pins it, applies any `graft.toml` layers from the shared cache and mounts it
through graftd; the FUSE server serves it with a read-only view (writes fail
EROFS) and prints the path on one line, with notes on stderr, matching Rust
0.5.0 (`parity_virtual.sh`: text, ref JSON and compare JSON match; `new
--json` matches on every key this seam owns, while Blood's new JSON still
omits `default_branch`). `graft compare <name> [--against REF] -- <command>`
runs the command confined (Landlock / Seatbelt) in the graft and in a
disposable writable copy of the ref graft, normalises timings, paths,
hex addresses, dates and test line numbers, and reports
`both_pass`/`pre_existing`/`yours`/`fixed`/`different` with the same text,
JSON and exit status as Rust. `graft radar --watch [--interval SECS] [--json]`
prints overlaps as they appear (`+`) and go (`-`); `graft mcp` wires
`graft_ref` and `graft_compare`, and `resources/subscribe` starts a detached
watcher that emits `notifications/resources/updated` when the radar overlaps
change. Benchmarks (medians of 5 runs, `results/virtual.csv`): new --backend
fuse Rust 0.0183 s / Blood 0.0294 s, ref create Rust 0.0052 s / Blood
0.0088 s, ref reuse Rust 0.0051 s / Blood 0.0085 s, compare Rust 0.0333 s /
Blood 0.0414 s.
