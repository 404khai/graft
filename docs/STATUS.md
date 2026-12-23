# Status

Phase checklist for Graft. Acceptance criteria are copied from
[AGENTS.md §9](../AGENTS.md#9-phases) and ticked only when met and verified.
Items marked *target* are performance goals; the PR that meets or misses
them records the measured number.

Follow-up from the Kinigami field report (ADR 0040): reflink list/status
derive a published-ancestry display base without changing integration's
recorded base or prune's existing work-at-risk guard. Status reports committed
and uncommitted path counts; reflink rings name their HEAD parent and uncommitted delta.
MCP run results always report a sandbox object with `confined: true` for
completed confined runs, including success.
Review hardening: dangling publication refs are skipped, detached registered
grafts still exclude their own branch, and unborn HEAD or display-base errors
retain the recorded base rather than breaking list/status.
Registered graft topic branches count as published only when checked out in
Root or another workspace, not solely in the graft being measured.
Status names the reference that published the effective base, what each
base is for, commits ahead of each base, and paths committed since the
recorded base, so work pushed from a graft stays visible; diff says on
stderr which base it compares against (Planx wave 3).
Status reads naturally on a graft nobody has committed in: "nothing
committed yet; N files changed vs base" replaces a zero that looked like a
failure, and a clean graft says "working tree clean". Landing without a test
gate points at the setting, and `graft integrate --help` documents
`[integrate] test` with a short example (Andre field report).
List names each graft's branch and HEAD, commits ahead of each base, the ref
that published its base, and a stale flag for a live or integrated graft
whose files are unreachable, so an orchestrating agent reads graft state
from `graft ls --json` instead of parsing tables (ADR 0045).

A file one side deleted and the other changed no longer stops a landing:
the change wins in both directions, the landing names the side that
deleted and the side that changed, and `graft rebase` and `graft radar
--forecast` report the same decision as a note (ADR 0054, Andre field
report pains 8 and 9). A deletion also drops the files named after it
(`game/foo.gd.uid` beside a deleted `game/foo.gd`) in integrate and in
rebase, on reflink and virtual grafts, or lists them under `[integrate]
sidecars = "report"`. Tests: `a_deletion_in_the_graft_loses_to_a_change_in_root`,
`a_change_in_the_graft_survives_a_deletion_in_root`,
`a_landed_deletion_drops_the_sidecars_it_leaves_behind`,
`sidecars_report_keeps_them_and_names_the_setting`,
`a_sidecar_the_graft_changed_stays`,
`rebasing_drops_the_sidecars_of_the_files_it_deletes`,
`a_rebase_keeps_the_file_a_graft_deleted_but_root_changed`,
`a_virtual_rebase_drops_the_sidecar_of_a_deleted_script`.

`graft radar --forecast [GRAFTS]...` replays a set of grafts onto the
target's head in memory with integrate's merger and reports each pair whose
changes would conflict, plus any that conflict with Root, without a
scratch checkout, a `[radar] test` or `graft trust` (Andre/CAPY-1 report).
`graft_radar` takes `forecast`/`names` for the same answer over MCP.

`graft ports` names the graft behind every listening TCP port — port, pid,
command and the working directory that ties them together — and `--free`
prints a port nothing is listening on and no live graft's blueprint has
reserved, for `PORT="$(graft ports --free)"`. The reading is honest about
itself: another user's process is invisible, the Linux reading counts the
listening sockets it saw but could not attribute while `lsof` cannot tell,
`--json` carries the same, and a reading that cannot look says nothing was
checked instead of reporting no port held (ADR 0083, Astrix field report).
Tests: `a_listening_process_in_a_graft_is_named_with_its_graft`,
`a_process_outside_every_graft_is_listed_as_outside`,
`free_names_a_port_nothing_holds_and_skips_one_that_is_bound`,
`free_prints_the_port_and_the_caveat_apart`,
`ports_says_nothing_was_checked_when_it_cannot_read_the_process_table`,
plus `ports_env_files_and_env_are_per_graft` and
`two_grafts_run_servers_and_tests_side_by_side` for blueprint ports.

Integrate's test gate and resolver get a writable `HOME`, XDG directories
and `TMPDIR` of their own under the Root's `tmp/`, outside the checkout
and removed afterwards, so a suite that writes a `user://` cache or logs
passes and cannot leak a `.gate-home/` into a landed commit; repository
commands run under `bash` when it is on `PATH` (else `sh`), `[integrate]
shell`/`[radar] shell` pin one, and a failing command names the shell that
ran it (ADR 0053, docs/sandbox.md; André/CAPY-1 report wave 2).

`[[layer]]` `build` and `toolchain` commands and `[blueprint.<name>]`
`setup` commands get the same home and temp directory as the gate, and
the same shell: `[shell] program` sets it for every command in
`graft.toml`, `[integrate] shell`/`[radar] shell` narrow it, and the shell
is part of what `graft trust` approves (ADR 0055). A build or setup
command that writes `$HOME` or `$TMPDIR` — `cargo`'s registry, `npm`'s
cache, an engine's `user://` data — passes and leaves nothing in the
operator's home. Tests:
`a_layer_build_gets_a_writable_home_and_temp_dir`,
`a_build_command_runs_under_bash`, `a_named_shell_runs_the_build_and_is_approved`,
`a_setup_command_gets_a_writable_home_and_temp_dir`,
`a_setup_command_runs_under_bash`.
Integrate applies the target's filter attributes, not the graft's, when it
replays commits and applies pending or squashed changes, so a target that
removed a filter lands the graft's clean contents.
Old sides use pre-change attributes, including filtered `.gitattributes` and
regular files replaced by symlinks; new sides use the resulting attributes.
Per-side file modes govern cleaning and smudging, preserving concurrent target
symlinks and avoiding double filtering of pending regular-to-symlink changes.

`graft adopt <path>` registers a directory an agent already made — a git
worktree of Root, a checkout, or a scratch copy — as a live graft, so
status, diff, radar, rebase and integrate work on it where it is; the
directory is recorded on the graft (`grafts.workdir`, format 21, ADR 0051)
and prune forgets the record without touching the files. A directory with
no repository of its own gets one written into it, sharing Root's object
store. `graft reopen <name>` returns a landed graft to live on the branch it
landed on, so a review round lands as fix commits on top of what already
landed; a range that landed on the target becomes history, and one that
landed on the graft's own branch stays its delta (ADR 0052). `locate` finds
a Root from a linked worktree of it and from inside an adopted directory,
and `graft init` there reports the existing Root. Tests:
`adopt_a_worktree_and_land_its_changes`,
`adopt_measures_from_the_ref_the_worktree_forked_from`,
`adopt_a_copy_writes_a_repository_and_keeps_its_files`,
`adopt_refuses_what_it_cannot_register`,
`prune_leaves_an_adopted_directory_alone`, `adopt_dry_run_writes_nothing`,
`reopen_lands_a_fix_round_as_new_commits`,
`reopen_does_not_revert_what_landed_meanwhile`,
`reopen_keeps_the_range_of_a_graft_that_landed_on_its_own_branch`,
`reopen_refuses_grafts_that_did_not_land`,
`registering_a_worktree_finds_the_root_it_belongs_to` (Andre/CAPY-1 report,
items 7 and 8).

Prune safety (GRAF-26, GRAF-29, ADR 0060): a graft that is not already pruned
is refused when its working tree holds work in no commit, whatever its state.
A landed graft is measured against the commit it landed, so the ordinary
`land`/`integrate` → `prune` flow needs no flag while edits left in its stale
tree are named; an adopted graft names what forgetting would drop and leaves
its files; a virtual graft is measured from the landed commit rather than its
base. `--discard` is the visible alias of `--force` that throws the work away.
Tests: `prune_refuses_uncommitted_edits_in_a_landed_graft`,
`prune_prunes_a_landed_graft_that_holds_only_what_landed`,
`prune_refuses_commits_made_in_a_landed_graft`,
`prune_after_reopen_is_refused_until_it_lands_again`,
`prune_refuses_edits_left_in_a_landed_grafts_tree` (graft land),
`prune_refuses_to_forget_an_adopted_tree_with_unlanded_work`,
`prune_refuses_to_forget_a_landed_adopted_tree_with_later_work`,
`prune_refuses_writes_made_to_a_landed_graft` (virtual).

Prune in use (GRAF-40, ADR 0077): prune also refuses while a process is
working in the tree it would delete — its working directory, executable or an
open file is inside — with code `graft_in_use`, naming each pid, command and
path, and taking `--discard` as the override. Linux reads
`/proc/<pid>/{cwd,exe,fd}`, macOS one `lsof -F pcfn` pass; `graftd` serving a
virtual mount is not a holder, an adopted graft's directory is not touched,
and a scan that cannot look warns that nothing was checked instead of claiming
the tree is free (`GRAFT_INUSE_SCANNER` forces a reading).
Tests: `prune_refuses_while_a_process_works_in_the_graft`,
`prune_refuses_while_a_process_holds_a_file_open_in_the_graft`,
`prune_discards_a_graft_a_process_is_working_in`,
`prune_of_a_graft_nothing_holds_is_unchanged`,
`prune_says_so_when_in_use_cannot_be_checked`,
`prune_names_a_process_found_by_lsof` (e2e `inuse`),
`graft_prune_refuses_while_a_process_works_in_the_graft` (mcp).

## Phase 0 — Foundation

Status: done (#1)

- [x] `cargo build`, `cargo test`, `cargo clippy -D warnings`, `cargo fmt --check`, `cargo deny check` pass on Linux and macOS in CI.
  - Understood on both platforms at the time. macOS keeps the checks Linux cannot answer (APFS test suite, NFS backend, `install.sh` under bsdtar, formula audit). Clippy, `cargo deny check` and the doc build are platform-independent and now run on Linux only: their macOS twins were cancelled unrun on the contended macOS runner pool and blocked merges too. Every job now has a `timeout-minutes`, the two release-plumbing macOS jobs run only on `main` and on PRs touching packaging, and `.github/workflows/ci-rescue.yml` reruns a run whose macOS jobs were never given a runner instead of leaving the merge blocked. It also sweeps every 15 minutes for a run still open hours later with its macOS jobs queued and nothing else left to do, and requeues those jobs once the wait reaches 30 minutes per attempt (measured 2026-12-16: a stuck queue now costs one requeue instead of a stalled PR).
- [x] `graft doctor` correctly reports reflink support on APFS and btrfs, and its absence on ext4.
  - APFS: supported (clonefile), on the macOS runner and locally.
  - ext4: not supported, on the Ubuntu runner and a loop mount.
  - btrfs and XFS (`reflink=1`): supported (FICLONE), on loop mounts in the privileged job.
- [x] Every non-FS crate has `#![forbid(unsafe_code)]`. Enforced by `repo_policy::unsafe_code_is_forbidden_outside_fs_and_sandbox`; `graft-fs` and `graft-sandbox` use `#![deny(unsafe_code)]` with per-module allows.

## Phase 1 — Root registry and metadata store

Status: done (#2)

- [x] `graft init` is idempotent and refuses non-git directories with a clear error.
  - `root::init_registers_then_is_idempotent`, `root::init_refuses_a_directory_that_is_not_a_repository`; also refuses bare and empty repositories.
- [x] Schema migrations are tested from an empty DB.
  - `graft-store/tests/migrations.rs`: empty directory, empty file, re-open, newer-version refusal, rollback of a failed migration, hash pin on released migrations.
- [x] Concurrent CLI invocations do not corrupt the DB (test with parallel processes).
  - `root::parallel_inits_register_each_root_once_without_corruption` (24 `graft init` processes over 2 repos, then mixed `init`/`root`), and `graft-store/tests/concurrency.rs` (8 processes writing 201 grafts and racing for one name). `integrity_check` is clean; 0 failures in 30 repeated local runs.
- [x] Graft names are validated (lowercase, digits, hyphens, ≤ 40 chars) and unique per Root.
  - `GraftName` (also: must start with a letter or digit and not end with a hyphen); a partial unique index among unpruned grafts; `names_are_unique_among_unpruned_grafts`.

## Phase 2 — Reflink grafts

Status: done (#3, #4)

- [ ] On APFS and btrfs, creating a graft of a 1 GB working tree uses < 5 MB of new disk (*target*), measured by `graft ls`.
  - 1 GiB in 10,000 files (`scripts/measure-graft-disk.sh`, `bench` workflow): APFS **804 KiB**, btrfs **808 KiB**, XFS 1.2 MiB. Met.
  - 1 GiB in 100,000 files, APFS (local): **7.7 MiB**. Missed. Nearly all of it is the graft's git index (8.0 MB, ~80 bytes per entry), the same size as Root's own index; gix cannot write the smaller index v4. Left unticked because it holds only for trees with fewer, larger files.
- [x] Two grafts from the same Root can be created, edited and pruned independently.
  - `grafts::two_grafts_are_independent` (e2e), conformance `independent_grafts`.
- [x] A graft never shares a git branch lock with Root or another graft.
  - `grafts::grafts_do_not_take_branch_locks`: Root and two grafts all have `main` checked out and commit on it; Root's branches and worktree list are untouched.
  - Still holds by default. Grafts registered as git worktrees (opt-in `[git] worktrees = true`, ADR 0036, `feat/graft-git-worktrees`) take a lock on their own `graft-live/<name>/live` branch only, like any worktree; `worktrees::a_registered_graft_cannot_take_a_branch_another_worktree_has` covers what that means.
- [x] Prune leaves no files, mounts or DB rows behind (verified by test).
  - `grafts::prune_leaves_nothing_behind`: no working tree, empty mounts dir, no rows, no `refs/graft/*`.
  - Removal retries a bounded number of times when a pass leaves a directory not empty (seen on the macOS runner with the 200k-file large fixture), and, between attempts, sweeps what is left by listing it all before deleting any of it (on the macOS runner `remove_dir_all` kept missing the same directory pass after pass); otherwise it names what is left: `backend::tests::*`, `reflink_backend::prunes_a_graft_with_many_files_and_nothing_else` (20,000 files, a read-only directory, a symlink to Root).
- [x] Copy fallback works on ext4 and prints a single clear warning.
  - `grafts::warns_exactly_once_when_copying_instead_of_reflinking` passes on the Ubuntu runner (ext4); the `bench` run on an ext4 loop mount printed exactly one warning and copied the 1 GiB tree correctly (`graft ls`: 1.0 GiB). `warns_once_when_graft_home_is_on_another_filesystem` covers the cross-filesystem case.
  - Since ADR 0044 the warning is shown once per Root and reason, not on every `graft new` (`[fs] copy_warning` changes that): `grafts::copy_warning_is_shown_once_per_root_unless_configured`.
- [x] `graft ls` shows `creating` instead of probing disk use or changes before a graft is ready.
  - `grafts::ls_reports_creating_without_measuring_an_incomplete_graft`.

## Phase 3 — Layer cache

Status: done (#5)

- [x] With a Node fixture, the second and later `graft new` calls do not run the install command.
  - `layers::node_fixture_reuses_node_modules_and_passes_npm_test_quickly` (real `npm ci`, required in CI) and `layers::builds_once_and_reuses_the_layer` (exact build count).
- [x] Changing the lockfile produces a new layer; the old one is kept while referenced.
  - `layers::a_lockfile_change_makes_a_new_layer_and_keeps_the_old`.
- [x] `graft gc` never removes a layer referenced by a live graft (tested).
  - `layers::gc_never_removes_a_referenced_layer`, `layers::gc_racing_graft_new_never_strands_a_graft` (6 `graft new` and 6 `graft gc` processes at once; 0 failures in 15 local runs), store and foreign-key tests.
- [x] Time from `graft new` to first passing `npm test` on the fixture is < 3 s after the first graft (*target*).
  - 0.13–0.16 s on Apple Silicon (APFS), measured by the Node e2e test.
- [x] `graft new --clone-ignored` uses Root's directory instead of a layer at the same path, cold or cached. Nested overlaps are refused before creation.
  - `layers::clone_ignored_overrides_a_layer_at_the_same_path`, `layers::clone_ignored_refuses_nested_layer_overlaps`.

## Phase 4 — Benchmark harness

Status: in review (`test/worktree-benchmarks`)

- [x] One command runs the whole matrix and produces the summary.
  - `bench/run.sh`.
- [x] Results are reproducible within ±10% across three runs on the same machine.
  - Linux (GitHub runner, XFS): 159 of 160 values within ±10%. The macOS runner (a VM) was not: 17 of 113; see `bench/results/macos-arm64-apfs/NOTE.md` at 62afd44 (those results are superseded by the Phase 8 baseline and kept in git history).
- [ ] Summary committed for at least one Linux and one macOS machine.
  - Linux: full matrix committed. macOS: small and medium only (large did not finish on the runner), with timings that are not reproducible. The Phase 8 baseline adds a macOS large run (1 and 4 agents), but its reflink cells errored in `graft prune`; see Phase 8.

## Phase 5 — Virtual filesystem: read path (Linux)

Status: done (PR #7)

- [x] `graft new` on the large fixture completes in < 1 s regardless of repo size (*target*).
  - Bench (GitHub ubuntu runner, XFS, 3 runs): median create 47 ms on large (≈200k files), 22–86 ms on medium, 22–38 ms on small, with the fixture's `node_modules` layer already cached.
  - Not met when the layer is not cached yet: the first graft of each cell took 18.1 s on large, because it builds the layer in a throwaway reflink checkout (≈11 s) and then removes that checkout (≈7 s). That is layer-build cost, not mount cost; fixing it is in scope for Phase 8 (performance).
- [x] `ls -R`, `cat`, `grep -r`, `rg` and `cargo check` / `tsc --noEmit` produce identical results in a graft and in Root.
  - `tools_see_the_same_tree_as_root` and `type_checkers_agree_with_root`, in the CI `fuse` job (rg and tsc required).
- [x] Daemon restart remounts existing grafts.
  - `a_restarted_daemon_remounts_grafts` (kill -9 graftd), in the CI `fuse` job.
- [x] Unmount on prune works even if a process holds files open (lazy unmount with a warning).
  - `unmounts_lazily_when_a_file_is_open`, `prune_unmounts_lazily_when_busy`, in the CI `fuse` job.

## Phase 6 — Delta store and op log

Status: done (PR #9)

- [x] Full backend conformance suite passes, including concurrent writers.
  - `passes_the_conformance_suite` in `crates/graft-fs/tests/fuse_backend.rs` (CI `fuse` job). The same operations pass through the view API on every platform (`crates/graft-fs/tests/view_writes.rs`).
- [x] Property test: replaying the op log from empty reproduces the delta exactly.
  - `crates/graft-store/tests/delta_props.rs`: replay equals the stored delta, and the overlay equals a plain filesystem model (300 cases each). Breaking tombstone handling on purpose makes it fail.
- [x] `git status` inside a graft matches `graft status`.
  - `git_status_matches_graft_status` (CI `fuse` job): adds, edits, renames, a chmod, a symlink, nested directories and ignored files.
- [x] Building and running the test suite of the medium fixture inside a graft succeeds.
  - `scripts/virtual-medium-fixture.sh` (CI `fuse` job): `npm test` passes in 221 ms inside the graft; after an edit inside it, `graft status` and `git status` agree. `graft new` took 4.5 s on that run because the `node_modules` layer was built cold (see Phase 8).
- [x] A crash (kill -9 of graftd) mid-write loses at most the in-flight operation; the delta is consistent on restart.
  - `a_crash_mid_write_loses_at_most_the_operation_in_flight` (CI `fuse` job: a completed write, a mkdir and a file still open when graftd is killed all survive); `a_crash_loses_nothing_written_before_it` through the view API.

Not measured: write throughput and in-graft build time against Root (the benchmark harness has no in-graft workloads; Phase 8 adds them).

## Phase 7 — macOS virtual backend

Status: done (#10, #11; benchmarks recorded in `docs/record-bench-baselines`)

- [x] No kernel extension or system extension approval required.
  - NFSv3 loopback served by `graftd` (nfsserve) and mounted with the built-in `mount_nfs`, as an ordinary user: no `sudo`, no extension, no approval (ADR 0009). Verified on macOS 27; the CI `nfs` job runs as the runner's user.
- [x] Conformance suite passes on macOS.
  - `passes_the_conformance_suite` in `crates/graft-fs/tests/nfs_backend.rs`, plus `git status` parity, `git commit`, layers, busy unmount and AppleDouble tests; the virtual graft e2e suite (including `kill -9` of graftd) also runs on NFS. Passed locally on macOS 27; CI `nfs` job.
- [x] Medium fixture builds and tests inside a graft on macOS.
  - `scripts/virtual-medium-fixture.sh` locally on macOS 27: `npm test` passes in the graft (3.1 s), again after an edit, and `graft status` and `git status` agree. Cold `graft new` took 28 s, nearly all of it building the `node_modules` layer (Phase 8).
- [x] Benchmarks recorded against the reflink backend on the same machine.
  - `bench/results/nfs-backend/` (Actions run 41999454838, GitHub `macos-latest` runner, APFS; timings not reproducible on that VM, disk numbers are). `graft new` on NFS is metadata only after the first graft: ≈50–60 ms against 3.7–4.0 s for reflink on medium, and 63 ms on large (4 agents) where a worktree takes 32 s. Disk added for 16 medium grafts: 44.9 MiB (NFS), 209.4 MiB (reflink), 2.9 GiB (worktrees). Prune on medium: ≈30 ms (NFS) against 1.6–2.7 s (reflink). The first NFS graft is slower than the first reflink graft (6.4 s against 5.5 s on medium, 60 s against 30 s on large), nearly all of it building the `node_modules` layer. 4 of 6 large reflink runs failed in `graft prune` (`Directory not empty`), fixed in `fix/prune-dir-not-empty`.

Known limits (ADR 0009): `fsync` on an NFS graft is not durable against power loss until the file is journaled; other local users could reach a graft's NFS port; no xattrs (AppleDouble files are refused); new directories are `0755`.

## Phase 8 — Performance: faster than worktrees

Status: deferred by the owner (2026-11-06). The owner chose to move on to Phase 9 and return to the remaining Phase 8 work at the end of all phases, before Graft is declared ready; this overrides AGENTS.md §3 rule 1 for this phase. No criterion below is met yet. Open items:

- The cold first graft on XFS is about 10% slower to create than a worktree (cloning a just-built layer).
- On a filesystem without reflinks (ext4) a graft is a full copy of the tree: as heavy on disk as a worktree, and only the lazy backends avoid that, at 6–46× the in-graft cost (ADR 0056).
- `rg`, `find` and small-file writes are 2–4% slower in reflink grafts than in worktrees.
- FUSE and NFS grafts are up to ≈40× slower than worktrees on in-graft workloads (NFS overwrites and AppleDouble traffic reduced, ADRs 0023–0024; `tsc` still ≈6× a reflink graft on macOS).
- Cache size limits in `config.toml`, tested fallbacks for every mechanism, and `graft doctor` reporting which mechanisms are active.
- The peak `graftd` memory test (large fixture, 16 grafts).
- Reproducible macOS results: the GitHub runner VM cannot reproduce timings within ±10%; this needs a dedicated Mac.

Progress so far, as stacked PRs. Done: in-graft workloads and the worktree gate (#12, ADR 0010). Profiling: `GRAFT_LOG=graft::timing=debug graft new` logs each step, `scripts/profile-graft-new.sh` compares them with `git worktree add` and `npm ci`, and the `Profile` workflow runs it on the bench runners (`test/profile-graft-new`).

Done: the lazy backend's read and write paths (ADR 0059, `perf/lazy-read-through-root`). A lower file is now served from Root's working tree once it hashes to the base commit's blob, so reads cost no decompression and share Root's page cache; the FUSE mount negotiates `readdirplus` (adaptive), `ATOMIC_O_TRUNC`, `PARALLEL_DIROPS`, `CACHE_SYMLINKS`, `ASYNC_DIO`, `clone_fd` and a worker per core, and answers `listxattr`/`getxattr` with `ENOTSUP` so `ls -l` stops asking per file. On the medium fixture on ext4 (`bench/results/linux-x86_64-ext4-lazy/`, 2 runs), against the Phase 8 baseline: `rg` 1 140 ms → 309 ms, `ls -R` 1 330 ms → 322 ms, `find` 165 ms → 118 ms, cold build 3.86 s → 1.91 s, 1 GiB write 6.78 s → 3.06 s, and a real `cargo build --release` of graft itself 118.5 s against 110.3 s for a worktree. Writes barely moved (9.0–12.8 s for 10 000 small files against 234–247 ms: each file is still two transactions and two FUSE requests), and the lazy backend still loses every metadata-heavy workload by 1.3–5.8×. Create is 25 ms and 1.8 MiB against 1 385 ms and ≈135 MiB for a worktree. `graft doctor` now reports whether reads come from Root's working tree.

Baseline before any optimisation (`bench/results/`; first recorded from Actions run 42005356393, now replaced by run 42113580319 on `main` with the prune fix; `gate.md` in each directory). Every gate fails today. The figures below are from 42005356393; with 42113580319 the Linux XFS gate is 31 beats, 12 ties, 14 losses, and the macOS large reflink cells have numbers (5 of 6 runs; one prune still failed after the retries). Profile of the first graft: `bench/results/profiles/` (cloning the freshly built layer is the cold loss on XFS). Done: parallel layer cloning (#16, ADR 0011): a warm graft now creates faster than a worktree on XFS and ext4; the cold graft on XFS still loses by about 10% (cloning a just-built layer). Tried and rejected: flushing the layer first, or cloning it into the cache instead (#17, see the profile notes). Done: a cache tree in every graft's index (#19, ADR 0012): `git status`, `git diff` and `git commit` now match or beat worktrees on XFS, and `git status`/`git diff` on ext4. Done: copying without reflinks (ADR 0056): files are created a whole directory at a time per worker, their index stats come from the descriptors the copy used (no second pass over the tree), and one `copy_file_range` per file replaces two plus a `fchmod`. At 100 000 files `graft new` on ext4 takes 1.6 s instead of 2.6 s (16 MB of tiny files) and 2.4 s instead of 4.3 s (925 MB), 1 405 282 syscalls become 905 336, and reflink creates fell 63–68 % on XFS (`bench/results/linux-x86_64-ext4-copy-path/`). The copy still duplicates the tree, so a graft on ext4 stays as heavy on disk as a worktree.
Done: the status walk of Root before a graft is planned is gone (ADR 0066): planning keeps only the merge walk over the two indexes, and each file's working-tree copy is compared with the stat Root's index recorded on the worker that would copy it, hashing the file only when its entry is racy (git's racy-git rule). Planning a graft at 100 000 files went from 140 ms to 23 ms and `graft new` from 2.06 s to 1.99 s, 0.315 s to 0.280 s at 10 000 files (`bench/results/linux-x86_64-xfs-2026-12-16-root-copy-check/`). A file Root has modified is still never copied, and a racy file with a clean filter is written from the object store rather than trusted on its stat.
Done: a graft's checkout is planned without per-file allocations and its index written once (ADR 0065): each job borrows its path from the index, Root's index is matched by one merge walk instead of a map, each stat is written once, files written from an object stream through 64 KiB buffers, and the final index streams into its lock file through a hasher instead of being serialised to memory and decoded back. Creating a graft at 100 000 files peaks at 66 MB instead of 102 MB (36 % less) and at 10 000 files at 19 MB instead of 23 MB, the second and third copies of a 256 MiB blob written from an object store are gone (799 MB to 275 MB, 0.55 s to 0.26 s), and creation is 6-10 % faster on the larger trees (`bench/results/linux-x86_64-*-2026-12-16-firstagent-*/`). Against a worktree that has run the `npm ci` its tests need, the first agent is at parity in time and 1.1x in memory (small: 0.50 s and 102.7 MB against 0.46 s and 91.4 MB; medium: 2.20 s and 199.6 MB against 2.31 s and 188.9 MB, five alternating rounds, `bench/results/linux-x86_64-xfs-2026-12-16-firstagent-attribution/`): the 3.8x and 19x in the baseline compare an end state with a step. The first agent on a Node repo still pays `npm ci`: 93 of its 103 MB and 0.30 s of its 0.43 s, which is why that cell is unchanged; deferring the install was rejected by the owner on 2026-12-16 (ADR 0065): a graft is complete when `graft new` returns, and 11 MB and 0.30 s are not worth an agent meeting a half-provisioned tree. Prune's 13 MB does not scale with the tree and is the CLI's own floor (5.1 MB of code, 6.2 MB to open Root, 1.3 MB for the lost-work check).
Done: `materialize --branch --push` writes the branch as objects instead of checking the base out (ADR 0062): only the changed blobs and the trees on their paths are written, the commit comes from `git commit-tree` with the same cleanup, trailers, author and signing, and the branch moves with one compare-and-swap ref update, so a failure leaves no branch behind. On the 10 000-file tree it went from 2.7 s to 0.37 s on XFS and 1.86 s to 0.25 s on ext4, against 0.44 s and 0.54 s for `git worktree add` + `git add` + `git commit` + `git push`, which it now beats; the Node and Rust fixtures went from 515/251 ms to 183/163 ms on XFS (`bench/results/linux-x86_64-*-2026-12-16-materialize*/`). What remains is the diff, the changed objects, the commit and the push itself.

- Linux, XFS, create matrix (188 of 189 values within ±10%): the default `graft` method beats worktrees on 40 values, ties 3 and loses 14. It wins on disk (≈10× less) and on ready time for later agents (213 ms against 535 ms on small). It loses on create for the first graft (398 ms against 71 ms on small, 3.74 s against 1.21 s on medium), on create for every medium graft (≈1.5 s against ≈1.2 s), on ready for the first agent on medium (≈3.9 s against ≈2.65 s, the cold layer), and on small-fixture prune (≈41 ms against ≈33 ms). `graft-fuse` loses 14, mostly the cold first agent (large: 16.5 s against 12.8 s to create).
- In-graft workloads, medium (XFS 16 of 19, ext4 18 of 20 within ±10%): the reflink `graft` ties worktrees on builds, tests, `ls -R` and writes, and loses on `git status` (30 ms against 24 ms on XFS, 42 ms against 36 ms on ext4) and, by 1–8%, on `git diff`, `git commit`, `rg` and (XFS only) `find`. `graft-fuse` loses all 11 workloads: `rg` 20–24× slower, `write-10k-small` 27–39×, `ls -R` ≈8×, cold build 6.5–7×.
- The whole suite re-run on `main` 4ef7025 after the landing work (`bench/results/linux-x86_64-{xfs,ext4}-2026-12-16/`, 2 runs, 3 samples; the gate now also scores the in-graft workloads, which the 2026-12-15 gate did not, so its loss count is not comparable):
  - Linux XFS, default `graft`: 38 beats, 5 ties, 2 losses on the create matrix (2026-12-15: 36/6/3), 11/4/3 on the workloads. `rust create x1/x4` now win. The two create-matrix losses are `small create x1` (527 ms against 109 ms) and `small prune x1` (72 ms against 68 ms, inside the spread). The first is the layer build, not the workspace: the first `graft new` in a Root builds `node_modules` (0.57 s, measured directly), which a worktree pays inside `ready` (0.56 s of its 0.67 s), and from the second agent on a create is 69 ms against 115 ms. The three workload losses are `git-commit` on rust (31 ms against 27 ms) and tree-10k (53 ms against 45 ms) and `rg` on rust (10 ms against 8 ms), all inside their spreads.
  - Linux ext4, default `graft`: 19 beats, 6 ties, 11 losses on the create matrix (2026-12-15: 17/7/12), 6/6/6 on the workloads. Eight of the eleven are disk rows (the copy fallback duplicates the tree), one is the same `small create x1` layer build, one is `small prune x1` (74 ms against 63 ms) and one is `rust ready, later agents x4` at 1.04x, inside the spread.
  - `graft-fuse` still loses 15 of 18 workloads on XFS and ext4, led by `write-10k-small` (10.7-12.2 s against 0.25 s, 40-48x), `find` (2.7-3.8x) and `rg` (1.7-4.2x).
- The whole suite regenerated in one pass on `main` 3be53fc, once the FUSE read-path fix (#147, ADR 0073) let a sustained run reach and pass `rust graft-fuse` (`bench/results/linux-x86_64-xfs-2026-12-16/`, with `-2026-12-16-large/` on the same commit and the ext4 suite; 3 runs, 5 samples, gate rendered from the same CSVs):
  - Default `graft`: 40 beats, 20 ties, 12 losses across the create matrix and the in-graft workloads. Every loss is a 6-70 ms cell; `git commit` is the only one whose direction repeats across runs (1.3x, 15-20 ms, git writing objects into the graft's private `.git`), the rest sit inside one side's spread (`git status` 41 against 41 ms, `find` 6 against 6 ms).
  - `graft-fuse`: 35 beats, 7 ties, 30 losses, all the read tax: `write-10k-small` 18-22x after #139 (11.08 s -> 4.77-5.80 s), `find` 3.7-7.2x, `rg` 4.2x, `ls -R` 1.9x, cold `cargo build` 2.2x, first agent on `rust` 3.33 s against 1.83 s.
  - `merge-to-main` on tree-10k is 1.12 s against 266 ms and still labelled not like-for-like; `land-branch-push` wins on all three fixtures (100 against 183 ms, 89 against 98 ms, 193 against 493 ms), and every method produced identical tree hashes.
  - `tree-100k` creates in 2.37 s against 7.36 s and adds 61.6 MiB against 850.7 MiB per agent; on ext4, where a graft copies, 55 ms against 140 ms at 1k files and 177 ms against 770 ms at 10k.
- macOS, APFS (runner VM, not reproducible: 35 of 138 matrix and 1 of 24 workload values within ±10%): on small and medium the reflink `graft` beats worktrees on 19 values, ties 18 and loses 1; `graft-nfs` beats 28, ties 8 and loses 2. On large every reflink cell errored in `graft prune` (`Directory not empty`), so the default backend has no large numbers yet (fixed in `fix/prune-dir-not-empty`); `graft-nfs` creates in 57 ms against 38 s and prunes in 34 ms against 17 s, but its first graft takes 70 s against 39 s. Inside a graft, NFS is 2–5× slower on `git` and `find`, 44× on a 1 GiB write, and its `write-10k-small` cleanup errored (`Directory not empty`).

Resumed (`perf/macos-grafts-and-integrate`, ADRs 0021–0024), from the owner's macOS benchmark report (Apple M3, APFS, heavily loaded; every number re-measured interleaved, see the profile notes):

- Reflink grafts 5–10× slower than worktrees for `git status`, `git diff`, `rg`, `find` and `tsc` on macOS: **not reproducible**. Interleaved on the same machine, a reflink graft is within noise of a worktree for every command, under `~/Library/Application Support` and elsewhere; Spotlight, Time Machine, xattrs, compression, the graft's `.git` and the path were checked (`bench/results/profiles/reflink-in-graft-macos-arm64-apfs.md`, `scripts/compare-in-workspace.sh`). Nothing changed.
- `graft integrate` (8.1 s for 4 grafts in the report): one scratch checkout per queue run while no gate or resolver runs, and layers linked only when one does (ADR 0021). Release builds, alternated: 4.3 s → 1.6 s for 4 grafts (`scripts/measure-integrate.sh`). Still ≈9× four `git merge`s (checkout, then a push and `update-ref` per graft). It now says when no test gate ran.
- `graft integrate` against `git merge --no-ff` plus the same gate (the landing suite's biggest loss: 12.8× on the 10k-file tree): the checkout is now a per-Root landing bay kept at the target's head and reset between landings instead of made and thrown away per request, and everything else the landing does became proportional to the change: one `check-attr` decides whether the filter round trip is needed at all, the landing's objects are copied into Root instead of pushed, the commit message comes from objects not `git log`, one `git add -A` plus `git diff-index` replaces a status walk and an add, each replayed commit costs two processes instead of five per file, Radar's pair scan is skipped below two live grafts, and Root is walked once per request instead of twice (ADR 0063, format v22). XFS: tree-10k 2.78 s → 1.59 s, small 1.36 s → 0.78 s, rust 2.67 s → 2.20 s; ext4: tree-10k 2.17 s → 1.49 s, small 1.14 s → 0.79 s. A Root's *first* landing still pays for the bay and for git rehashing a freshly written index (see the report); a queue of four grafts on tree-10k went 3.75 s → 2.84 s, and a warm single landing 0.57 s against the baseline's 0.38 s.
- The whole suite on `main` 4ef7025 puts `merge-to-main` at XFS tree-10k 1.29 s against 0.36 s for `git merge --no-ff` plus the same gate (2026-12-15: 2.50 s against 0.20 s ±98%), small 0.77 s against 0.25 s (1.13/0.23), rust 2.23 s against 1.88 s (2.39/1.75); ext4 tree-10k 0.99 s against 0.38 s (2.00/0.31), small 0.93 s against 0.29 s (1.24/0.30), rust 2.16 s against 1.94 s (2.48/1.83). `materialize --branch --push` beats `git add`/`commit`/`push` on tree-10k (277 ms against 505 ms XFS, 169 against 477 ms ext4) and is within noise elsewhere. What is left of the integrate gap on a fresh Root is the bay's checkout (~0.23 s, once per Root), Root's dirty-tree walk (0.27 s first, 0.03 s later) and the per-commit replay (0.28-0.46 s).
- Staging a landing no longer pays git's racy-index rehash: `git add -A` rehashes every entry written in the same whole second as the index, which is every file of a checkout just written (400-650 ms on tree-10k, up to 3.9 s on a busy volume). The landing now stages the paths `graft status`'s comparison reports and `git add`s exactly those. That comparison cannot see a gate that rewrites a file in place to the same length and restores its mtime — the index's `ctime` field holds the file's birth time, not its change time — so staging also takes every tracked path whose inode change time moved since a snapshot taken just before the gate ran, which no process can set back (ADR 0064, correction in graft#123). Handing those paths to `git add` was not enough: `add` skips a file whose recorded stat still matches, and it keeps the inode change time in whole seconds, so the same write in the same second as the index entry was dropped on 8 of 40 landings on APFS. Staging now drops those paths' index entries before adding them, which has nothing left to compare (ADR 0069). Interleaved on tree-10k, XFS, first landing in a fresh Root: 4.31 s → 2.21 s; on 250 and 1 000 files it is within noise, since the cost removed is proportional to the bytes rehashed.
- NFS grafts 7–25× slower for `tsc`: graftd's write path was the cost. Overwrites are journaled once through the write handle with no copy-up (ADR 0023), and AppleDouble files are refused as unsupported so the client stops retrying (ADR 0024). A rebuild's graftd time fell from ≈31 s to ≈10 s; interleaved, `tsc` went from 27.4 s (`main`) to 18.8 s, still ≈6× a reflink graft (`bench/results/profiles/nfs-tsc-macos-arm64-apfs.md`, `scripts/profile-nfs-ops.sh`). Open: group commit of journaling, the staging-row insert per opened file, one AppleDouble round trip per new file.
- Layer builds no longer flood `graft new` (output kept in `logs/`, `--verbose` streams it; format v13), and `graft doctor` warns about the space in the macOS graft home (kept, ADR 0022).

- [ ] On the default backend, a graft beats the worktree baseline on create time, time to first passing test (cold layer cache included), disk added and prune time, for every fixture and agent count, on Linux (ext4, and XFS or btrfs) and macOS (APFS).
- [ ] On the default backend, every in-graft workload (build, rebuild, test, git, search, walk, writes) is at least as fast as the worktree baseline, and beats it wherever the backend can, on Linux and macOS. (Relaxed from "beats" with the owner's approval: a real-directory backend can match a worktree inside, not reliably beat it; ADR 0010.)
- [ ] No backend is slower than the worktree baseline on any metric; on ext4 the reflink backend at least matches it.
- [ ] Conformance suite, op log replay property test, crash-consistency test and e2e suite pass on every backend with every optimisation enabled; existing tests are only added to.
- [ ] Every caching mechanism is tested for immediate visibility within a graft and isolation from Root and other grafts.
- [ ] `fsync` and crash guarantees are unchanged from Phase 6 (`kill -9` of `graftd` mid-write, optimisations enabled).
- [ ] Every fallback path is tested, and `graft doctor` reports which mechanisms are active.
- [ ] Peak `graftd` memory stays within the configured cache limits on the large fixture with 16 grafts.
- [ ] Results are reproducible within ±10% over three runs on a machine that can reproduce them.

## Phase 9 — Bud and Ring

Status: done for virtual grafts (FUSE, NFS), PR #21, ADR 0013. Scoped with the owner (2026-11-07): bud, ring and rewind are features of virtual grafts; reflink grafts (no delta, no op log) refuse them with an error naming the virtual backend. Revisited when the deferred Phase 8 work chooses each platform's default backend.

- [x] Bud of a graft with 1,000 changed files completes in < 200 ms (*target*).
  - Virtual: `bud_time_with_a_thousand_changed_files` (whole `graft bud` command, debug build, NFS on macOS 27, load average ≈15): 78, 79 and 185 ms, median 79 ms. CI `fuse` and `nfs` jobs print theirs. Reflink grafts are out of scope (see above).
- [x] Rewinding then re-applying produces an identical delta (test).
  - `rings_and_rewinds_keep_replay_exact` (property test, 300 cases: rewind restores the ring's delta exactly, rewinding to its `undo-<seq>` ring restores the delta from before, and replaying the op log still equals the delta), `rewind_restores_a_ring_and_its_undo_ring_reapplies`, and end to end `bud_ring_and_rewind_round_trip` (`graft status` identical after re-applying).
- [x] Pruning a graft does not remove blobs used by its buds or rings.
  - `pruning_a_source_keeps_the_blobs_its_bud_uses`, `rings_keep_their_blobs_until_their_graft_goes`, and end to end: after `graft prune v --force` its bud still reads every file, and pruning the bud too leaves `blobs/` empty.

## Phase 10 — Sandboxed run

Status: in review (`feat/sandboxed-run`, ADR 0014). Landlock on Linux and a generated Seatbelt profile on macOS, no namespaces yet (see ADR 0014: no private `/tmp` mount or PID namespace; `TMPDIR` points at a private per-graft directory instead).

- [x] A test process inside `graft run` fails to write to Root's working tree, another graft, and `$HOME` (outside allowed paths).
  - `writes_outside_the_graft_are_denied` (reflink graft; also a rename into another graft) and `run_tags_the_op_log_and_stays_in_the_mount` (virtual graft). Passed locally on macOS 27 (Seatbelt, reflink and NFS); Linux (Landlock) runs in the CI `test` and `fuse` jobs. Removing the profile's deny rule makes the test fail.
- [x] Common agents and toolchains run normally inside the sandbox (test with a fixture script that runs git, cargo/npm and a network call if allowed).
  - `git_cargo_and_the_network_work_inside_the_sandbox`: `git add`/`commit`/`status`, `cargo run --offline`, and a loopback HTTP request with `curl`. npm is not in the test (this Mac's node is broken); node's `os.tmpdir()` was checked by hand to follow the private `TMPDIR`.
- [x] Clear error messages when the kernel lacks Landlock support.
  - `graft run` refuses before starting anything, naming the kernel requirement (5.13+, `landlock` in `/sys/kernel/security/lsm`); `graft doctor` reports the sandbox mechanism. The tests check that message on a kernel without Landlock, but every CI runner has Landlock, so that branch has not run in CI.
- [x] Report logged Seatbelt write denials even when the child exits 0, without changing its exit status.
  - `a_successful_run_warns_about_refused_writes` and `graft_run_reports_sandbox_denials_on_exit_zero` cover the CLI warning and MCP result on macOS.

Follow-up from the Kinigami field report (ADR 0039): `graft exec` runs a
trusted command in the graft, without confinement or a shell. E2E tests
cover paths with spaces, explicit Root selection, process status, refusal
of unavailable grafts, and on-demand remounting.

Follow-up from the Planx field report: landing a patch made on another
machine needs no new command. `graft exec <name> -- git apply -` (or
`git am`) reads it on stdin and fails whole on a conflict;
`exec_applies_a_patch_from_another_machine_or_fails_whole` covers a
`graft diff` from a second Root and `$GRAFT_HOME`, `graft status` after
it, and a rejected patch leaving the graft unchanged. README documents it.

## Phase 11 — Blueprints

Status: done (PR #23, ADR 0015). Not done: the optional Linux network namespace (apps bind a reserved port instead).

- [x] Two grafts of the web fixture run their dev servers and test suites at the same time with no port or database collision.
  - `two_grafts_run_servers_and_tests_side_by_side` (throwaway Postgres cluster): two `python3 -m http.server` dev servers on each graft's `{{port.app}}`, and both test scripts at once, each writing to and reading its own `app_dev_<graft>` database; the template stays untouched. Passed locally on macOS; CI `blueprint services (linux)` job.
- [x] Prune removes the graft's database, volumes and port reservations.
  - Databases and ports: the test above and `ports_env_files_and_env_are_per_graft`. Docker volumes and networks: `docker_resources_are_namespaced_and_pruned`, which only runs in the CI `blueprint services (linux)` job (no Docker daemon on this Mac).
- [x] Template rendering errors are reported with file and line.
  - `template_errors_name_the_file_and_line_and_leave_nothing` (`graft.toml:2:25`, `conf/app.env.template:2:7`) and the parser's unit tests.

## Phase 12 — Radar

Status: done (PR #24, ADR 0016). Radar runs in the CLI over every live graft's changes (both backends), not from graftd op-log events: the default reflink backend has no op log. graftd emits no Radar events yet; the MCP phase can use `graft radar --json` or add a stream.

Radar searches one Root. When another Root of the same repository exists on the machine (ADR 0074), `graft radar`, `--check` and `--forecast` say so and name it: `second_roots` in `--json`, a `warning:` line in the text, and green verdicts scoped to this Root ("No overlaps between live grafts of this Root."). Cross-Root scanning is not done; a graft under another Root can collide with these and radar cannot see it.

- [x] Two grafts editing the same function are reported at symbol level within 5 s of the second write (*target*).
  - `watch_reports_a_symbol_overlap_within_five_seconds` (`graft radar --watch`, 1 s interval, reflink grafts): 0.54–0.58 s after the second write, three runs locally on macOS (debug build, load 13–40). `radar_sees_virtual_and_reflink_grafts` covers virtual grafts (NFS locally, FUSE in CI).
- [x] Edits to different functions in the same file are reported at path level only.
  - `same_function_is_symbol_level_and_different_functions_path_level`, plus unit tests for Rust, TypeScript, Python and Go (methods are qualified by their type, so different methods of one class do not overlap).
- [x] A seeded behavioural conflict (both pass alone, fail together) is detected by speculative merge.
  - `a_seeded_behavioural_conflict_is_detected`: one graft renames a function, the other adds a caller of the old name in the same file; each passes alone, the file merges cleanly, merged the test fails with `NameError`. `--check` with three speculative runs took 0.5–1.0 s. Fixing the caller clears it. `textual_conflicts_are_reported_without_running_tests` covers merge conflicts.
- [x] Radar adds < 5% overhead to write latency (*target*).
  - Radar is not on the write path. `write_latency_with_radar_watching`: 2,000 small writes in a reflink graft took ×0.97 as long with `graft radar --watch` at its default 1 s interval (no measurable overhead). **At `--interval 0.1` it was ×1.30–×1.54** (each scan is a git status of every graft), so the target holds only at the default interval or slower. Measured on this loaded Mac, not a quiet machine.

Follow-up (Astrix ASTR-1 report 3, ADR 0082): a path overlap said only that
two grafts changed the same file, so a crew that saw it had to fetch the
sibling branch and read its diff (their edit at line ~247, the other's at 14
and 200–215: no collision at all). Every path and symbol overlap now carries
each graft's hunks — the base lines it rewrites, as `graft diff` groups them,
without context lines — and a verdict: `disjoint` when no line is shared,
`overlaps` when one is, `identical` for the same bytes, `binary` where lines
mean nothing. The text report bounds it to three ranges per graft
(`disjoint: no-orbs 1 (247–248); studio-eyes 2 (14, 201–203)`), `--diff`
prints the hunks in `graft diff`'s format, and `--json` gains `hunks` on each
row (additive: no key it already had changes, and rows that come from a merge
or a test run carry none). `hunk_ranges_tell_disjoint_edits_from_colliding_ones`
covers the reported case, `renames_binaries_and_deletions_get_a_verdict` the
rename, binary and deletion cases, and
`json_keeps_its_keys_and_adds_hunks_additively` the JSON shape.

## Phase 13 — Integrate

- [x] Preserve ordered graft commits and authors by default; explicit CLI/MCP
  squash, candidate/landed hash lists, and atomic final-tree gate (ADR 0041).
  Regression coverage includes merge topology and final trees, filtered replay
  contents, successful gate edits, disabled scratch Git hooks, and one layer
  checkout across multiple replay and uncommitted-change conflicts.

Status: done (PR #25, ADR 0017). Integration happens in a scratch reflink checkout of the target's head; Root's working tree is never written except with `--update-checkout`. Pushing a branch and opening a PR is opt-in (`mode = "push"`, `pr = true`), tested offline against a local bare remote and a stand-in `gh`. `graft rebase` works for both backends; for virtual grafts a `rebase` op starts a new op log epoch (`a_virtual_graft_rebases_onto_a_new_head`). Symlinks land as symlinks (`symlinks_land_as_symlinks`).

Diagnostics (ADR 0050): a conflict reason names the merge steps that left it and never blames a tool that was not tried, with Mergiraf's absence as a separate note only when it is absent (`integrate_conflicts_do_not_blame_a_missing_tool`). A commit-by-commit replay conflict is not reported when the graft's change as a whole merges cleanly: it lands as one commit and says so (`integrate_lands_a_change_whose_history_replay_conflicts_alone`). A landing that drops changes the target made since the graft's base is reported by name, without changing what lands (`integrate_warns_when_it_drops_newer_changes_on_the_target`, and `integrate_keeps_quiet_when_the_merge_keeps_the_targets_changes` for the merge that keeps them).

- [x] Non-overlapping grafts integrate with zero manual steps.
  - `non_overlapping_grafts_integrate_unattended`: two reflink grafts land in one `graft integrate a b` through a test gate, preserving the original commit plus final commits for uncommitted changes (with `Graft:` trailers); `a_virtual_graft_integrates` covers a virtual graft (NFS locally, FUSE in CI).
- [x] A reordering conflict that line-based git merge fails is resolved by the structural merge step (fixture).
  - `a_reordering_conflict_is_resolved_structurally`: two grafts add different fields at the same place in a Rust struct; `git merge-file` conflicts, Mergiraf 0.20.0 merges both. Locally with Mergiraf built into a scratch directory; CI `integrate with mergiraf (linux)` job with `GRAFT_TEST_MERGIRAF=1`. Without Mergiraf the same fixture stops as a conflict that says so.
- [x] A failing test gate returns the graft to `Live` with the failure output attached.
  - `a_failing_gate_keeps_the_graft_live_and_root_unchanged`: the entry is `failed` with the gate's output in `graft queue`, the graft stays `live`, and lands once fixed.
- [x] Root never receives a commit that failed the gate (test).
  - Same test: the target ref and Root's object count are unchanged after the failed gate and after a `--dry-run`; replay candidates remain in scratch until the final-tree gate passes.
- [x] Output is plain git history: `git log` and `git fsck` are clean.
  - Every landing test runs `git fsck --strict` and checks Root's working tree is untouched; no staging refs are left.
- [x] Another thread's uncommitted work in Root does not block a landing that does not touch those files (ADR 0048).
  - `allow_dirty_lands_when_root_changes_are_outside_the_landed_files`: with `--update-checkout --allow-dirty`, the landing fast-forwards Root while a disjoint file stays modified with its uncommitted content; `allow_dirty_refuses_changes_that_overlap_the_landing` refuses (also under `--dry-run`) with code `root_dirty_overlap`, naming the path, and moves nothing; `allow_dirty_refuses_an_untracked_file_the_landing_would_overwrite` covers an untracked file in the way; `allow_dirty_needs_update_checkout`.
- [x] Requests that can never run again can be cleared from the queue, and nothing else (ADR 0049).
  - `queue_prune_removes_only_requests_that_cannot_run`: `graft queue --prune` leaves a landed request and a failed-but-live graft's request alone, removes the request whose graft was pruned (after listing it, and not under `--dry-run`), and `--all` clears the rest.

## Phase 14 — Scheduler

Status: done (PR #26, ADR 0018). Partitioning is Louvain in a fixed order with Leiden's connectivity refinement (no new dependency). Claims are enforced at write time for virtual grafts (graftd's admission hook) and at integrate time for reflink grafts, whose writes never pass through Graft; `graft claim` asks explicitly.

- [x] On a fixture task touching three modules, the plan places tightly coupled files in the same node.
  - `tests/fixtures/tasks/three-modules.md` over the project `three-modules.sh` writes: billing, users and search each land in one node (`coupled_files_share_a_node_and_the_hub_goes_first`, `plans_the_fixture_with_the_contract_first`).
- [x] Hub-file changes are always in the first node.
  - `app/types.py`, imported by all six module files, is the contract node; every other node depends on it, and `graft plan --apply` creates only the contract until it has landed (`apply_creates_ready_nodes_and_claims_enforce_them`).
- [x] Admission rejects a write to a symbol claimed by another live graft and names that graft.
  - Virtual grafts: `a_write_to_a_claimed_symbol_is_refused` (NFS locally, FUSE in CI): the refused write is not journaled, and `graft claims` shows `rejected: lib.py::total is claimed by graft holder`; a write to an unclaimed symbol of the same file is journaled. Reflink grafts: `graft integrate` stops with the verdict, and `graft claim` refuses. A later node of the same plan is `queued` behind an earlier one (`a_later_node_is_queued_behind_an_earlier_one`).
- [x] Plans are deterministic for the same input.
  - `plans_are_deterministic` (repeated, and with the task's lines reversed) and byte-identical `graft plan --json` output across runs.

## Phase 15 — MCP server

Status: done (PR #27, ADR 0019). The server runs the `graft` binary for each tool (one implementation, so the MCP tools keep every CLI safety check); graftd is reached through the CLI as before. Radar events are MCP resource subscriptions (`graft://radar`, `graft://radar/<graft>`), not logging notifications, which the SDK deprecates (SEP-2577).

Follow-up from the first agent session over MCP (`reports/graft-mcp-report.md`, ADR 0025, `feat/mcp-agent-ergonomics`): failed calls return JSON `{code, message, hint, output}`; hints name MCP tools; `graft_list` and `graft_status` return JSON; `graft_rewind` added; a failed virtual create no longer leaves graftd running. The first complete agent session (`reports/graft-mcp-report3.md`: every step, every safety check held, no blockers) led to ADR 0026 (`feat/mcp-structured-results`): `graft_run` returns `{exit_code, signal, stdout, stderr, duration_ms, timed_out}`; refusals have their own codes (`work_would_be_lost`, `checkout_would_fall_behind`, per-request integrate codes) with MCP wording; a dry run applies the checked-out-branch rule; every tool but `graft_diff` returns JSON; list, status and the server instructions name the Root and version; layer-build failures name their `PATH`; `graft_plan` expands directories and reports what it could not place. Still open: per-graft integrate commit messages.

Follow-up from the Astrid field report (`reports/graft_report_astrid.md`, two features landed over MCP on a Rust + Swift repo): `graft_init` registers Root over MCP, and `graft mcp` now starts in any git repository (an unregistered one fails with code `not_registered` and hint `call graft_init`); `graft_path` returns a graft's path as JSON.

Follow-up from the Astrid field report (`reports/graft_report_astrid.md`, ADR 0027): `graft integrate --create-branch` creates a missing target at Root's HEAD, and `--test COMMAND` gates one call without `graft.toml` or `graft trust` (`create_branch` and `test` on `graft_integrate`).

Follow-up from the Astrid field report (`reports/graft_report_astrid.md`, ADR 0028): `graft prune` moves the working tree aside and deletes it in the background (`--wait` for the old behaviour; `graft gc` finishes an interrupted delete), and `graft_list` measures disk use only with `disk: true` (`graft ls --no-disk`); the disk walk itself now runs on up to 8 threads. With a 1.9 GB `target/` on APFS, prune went from 0.45 s to 0.01 s.

Follow-up from the Astrid field report (`reports/graft_report_astrid.md`): `graft new --clone-ignored target,web/node_modules` (`clone_ignored` on `graft_new`) reflinks git-ignored directories from Root's working tree into a new reflink graft, with no build and no `graft.toml`. 17 GB / 173k files on APFS: 14.5 s, against 36.8 s for `cp -c -R`.

Follow-up from the Astrid field report (`reports/graft_report_astrid.md`, ADR 0029): a failed `graft run` on macOS names the writes the sandbox refused (`sandbox: {denied, hint}` in `graft_run`), read from Seatbelt's log by a per-run tag; `--dev-caches` (`dev_caches`) makes toolchain caches writable; `graft_run` takes `write`; a failed SwiftPM run explains that SwiftPM's own sandbox cannot nest and suggests `--disable-sandbox`. A Swift package's `swift test` now passes inside `graft run`.

Follow-up from the Astrid field report (round 4, ADR 0075 and ADR 0076): `graft path`, `graft status`, `graft diff`, `graft prune` and `graft run` find a graft by name from any directory — this Root first, then the one registered Root that has that name — so a helper script outside every repository works; a name two Roots use is refused with `ambiguous_graft` until `--root` picks one. `graft run --cwd <dir>` (`cwd` on `graft_run`) starts the command in a subdirectory of the graft, with a path that leaves the graft refused. `--clone-ignored` already took a directory a `.gitignore` in a subdirectory ignores (a SwiftPM `apps/app-mac/.build`), pinned by `clone_ignored_takes_a_directory_a_nested_gitignore_ignores`.

Diagnostics (ADR 0030, `feat/diagnostics-report`): `graft doctor --json`; `graft doctor --report` (`--report-to FILE`) writes one redacted JSON bundle for bug reports (findings, Roots with schema version and integrity, graftd status and log tail, crash files); `graft` and `graftd` write panics to `$GRAFT_HOME/crashes/`; `graft_doctor` exposes both over MCP. Request IDs (ADR 0031, `feat/request-ids`): every command has one (`$GRAFT_REQUEST_ID` or random), on its log lines and sent to graftd, which logs each request with it; MCP errors carry `request_id`; `run/graftd.log` rotates to `graftd.log.1` at 8 MiB when graftd starts; logs are colour-free off a terminal. `graft fsck` (ADR 0032, `feat/graft-fsck`): read-only check of the database, op log replay against the delta, blob existence and hashes, layers, working trees and stray `mounts/` entries; `graft_fsck` over MCP; the FUSE/NFS lifecycle test runs it after real writes. `graft stats` (ADR 0033, `feat/graftd-stats`): per-operation counts, errors and latency (mean, bucketed p50/p99, max) for every FUSE/NFS request, content cache hits, uptime, mounts and Linux RSS, from graftd over JSON-RPC; `graft_stats` over MCP; included in `graft doctor --report`. Opt-in telemetry (ADR 0034, `feat/opt-in-telemetry`): off by default; `graft telemetry on|off|status|show|send`; anonymous per-command events queued locally and sent daily, in the background, only to a configured `[telemetry] endpoint` (no default); `DO_NOT_TRACK` respected; `graft_telemetry` over MCP (status and off freely, on only with `confirm: true` at the user's request). Collector (ADR 0035, `telemetry/collector/`): a Cloudflare Worker on D1 (free plan) that checks each event against an allow-list and stores daily counts only, with a token-protected `/v1/summary`; deploy steps in its README.

Follow-up from a fleet Captain's question (ADR 0089, `feat/mcp-land-compare`): the three commands an orchestrating agent calls in a loop were the three `graft mcp` did not serve, so a Captain on MCP had to shell out for `land` or rebuild it from `graft_integrate` plus `git commit` and `git push`. `graft_ref`, `graft_compare` and `graft_land` are now tools in the existing shape (typed parameters mirroring the CLI's, the CLI's JSON, coded refusals with hints naming MCP arguments, the CLI's safety: ref grafts stay read-only, `land` refuses a dirty Root, `push` on materialize needs `confirm`), with `graft_materialize` and `graft_ports` alongside them. `graft_compare` returns the verdict and the normalised evidence and treats `yours`/`different` as successful calls; `graft_land` reports the failing request's code (`root_not_clean`, `push_rejected`) rather than the CLI's coarse `landing_failed`. Tests: `ports_over_mcp`, `materialize_over_mcp`, `land_over_mcp_refuses_a_dirty_root_then_pushes`, `land_over_mcp_pushes_nothing_when_the_push_is_rejected`, `ref_and_compare_over_mcp` (fuse/nfs jobs).

- [x] An MCP client test harness can run the full cycle: plan → new → run → radar → integrate → prune.
  - `an_agent_runs_the_whole_cycle_over_mcp` drives `graft mcp` with raw JSON-RPC over stdio: plan, two grafts, `graft_run` edits (and a refused write outside the graft), Radar as a tool, a resource and a subscription (`notifications/resources/updated` arrives), a dry-run and a real integrate, and prunes.
- [x] Tool schemas are documented and covered by snapshot tests.
  - `tool_schemas_are_stable` (insta) pins every tool schema; `docs/mcp.md` is generated from them.
- [x] Destructive tools refuse without confirmation.
  - `graft_integrate` and `graft_land` (unless `dry_run`), `graft_prune` with `force`, and `graft_materialize` with `push` return a tool error asking for `confirm: true`; unit tests and the end-to-end cycle check both.

## Phase 16 — Materialize, hardening and first release

Landlock warnings name only missing required write rights, using the kernel ABI reported by the landlock crate. ABI 3 and newer no longer warn merely because optional newer rights are unavailable.

Follow-up from the Planx field report: `graft diff --stat` prints a git-style diffstat (`stat` on `graft_diff` over MCP); a bare `graft diff` uses the graft containing the current directory, else summarises every live graft. A global `--root PATH` selects the Root for any command (replacing the `exec` and `mcp` flags of the same name, which keep working), and from a directory in no repository graft uses the one registered Root below it or lists the candidates. Tests: `diff_stat_summarises_a_graft`, `bare_diff_uses_the_graft_it_runs_in`, `bare_diff_in_root_summarises_every_live_graft`, `a_parent_directory_finds_the_one_root_below_it`, `a_parent_directory_with_several_roots_lists_them`, `a_directory_with_no_root_below_it_is_still_not_a_repository`.

`graft diff` patches preserve added/deleted file modes and empty-side hunk offsets; a git-apply round-trip covers regular files, executables, symlinks and empty files.

A `graft ref` name taken between its lookup and its insert is a lost race, not a failure (KHA-20, `fix/ref-name-race`): `refs::create` treats `StoreError::NameTaken` from its insert as another `graft ref` of the same revision winning, looks the graft up by name and serves it when it is that revision's ref graft (the behaviour a second sequential call already had), and says which graft took the name otherwise (`name_taken`). It matters over MCP, where `rmcp` dispatches tool calls concurrently, so a client that pipelines two `graft ref` calls for one revision gets one graft and two paths instead of a spurious error. `$GRAFT_TEST_REF_RACE_HOLD` parks a `graft ref` between its name check and its insert so the interleaving is certain in a test instead of occasional: `two_refs_of_one_revision_that_cross_share_one_graft` fails on the previous code with `a graft named ref-<sha> already exists` and passes with the fix (fuse/nfs jobs).

Status: in review (`chore/first-release`, ADR 0020). Chunk-level copy-up is not done: no measurement shows whole-file copy-up as a cost (it stays with the deferred performance work). Licensed MIT, the maintainer's choice.

What a landing wrote is now reported where it happens (ADR 0080, `feat/landing-report`): `graft materialize --branch` prints `landing: 12 paths (8 added, 3 modified, 1 deleted)` from `git diff --name-status` of the commit it made, `graft land` and `graft integrate` print the same per landing and in their JSON (`landing: {paths, added, modified, deleted, changes: [{path, status}]}`), and `graft materialize --dry-run` prints that set for a landing that has not happened while writing nothing (no objects, no branch, no push). `graft new` reports the tree it made (`working tree: 812 files and 1 symbolic link, 12.4 MiB`) from the stat each file was already written with, so no walk was added. Tests: `a_dry_run_names_exactly_the_paths_the_landing_writes` (the dry run's set equals git's diff of the real commit, for a new branch, `--append` and `--parent`), `a_dry_run_writes_nothing`, `a_landing_says_how_many_paths_it_wrote`, `land_reports_what_it_put_on_the_branch`, `integrate_reports_the_paths_the_landing_wrote`, `new_says_how_big_the_working_tree_it_made_is`, and in graft-root `changes_with_edits_names_what_committing_the_tree_changes` and `a_change_the_clean_filters_erase_is_not_a_change`.

Materialize for pull requests (ADR 0042, `feat/materialize-pr-workflow`): `graft materialize --branch` takes `-m`/`-F`, `--trailer`, `--no-graft-trailer`, `--author`, `--parent`, `--append` (refuses to undo changes already on the branch) and `--push [REMOTE]`; `graft prune` accepts a graft whose files are exactly a commit on a local, remote-tracking or pushed branch (`saved_on` in JSON) and its refusal hint names materialize, push and `--append`. Tests: `materialize_writes_the_message_trailers_and_author_given`, `materialize_append_adds_only_new_work_to_the_branch`, `materialize_push_sends_the_branch_to_the_remote`, `prune_accepts_work_that_is_on_a_materialized_or_pushed_branch`.

- [x] Materialize round-trips: materialize → edit → re-import produces the expected delta.
  - `materialize_edit_and_import_round_trips`: a graft materialized to a directory, edited as plain files (change, add, delete, `chmod +x`, symlink) and imported into a fresh graft and back into the original gives exactly the expected changes in both; a branch round-trips the same way; importing an unchanged export changes nothing. `graft import` is the re-import command.
- [x] 24 h of fuzzing with no crashes.
  - Five cargo-fuzz targets (`fuzz/`): the FUSE/NFS request handlers (with an op-log-replay oracle), op log decoding, every `graft.toml` parser, templates, and tree-sitter analysis. `Fuzz` run 43310054085: each target fuzzed 24.5 h (five rounds of 17,641 s, corpus carried over) with no crash: 3.8 M request sequences, 4.6 M op log row sets, 58.8 M `graft.toml` texts, 16.7 M source pairs and 658.6 M templates.
- [x] README states measured results, not targets.
  - "Measured results" quotes the committed benchmark run (42113580319), including where grafts lose to worktrees.
- [x] Release workflow produces signed binaries for both platforms.
  - `.github/workflows/release.yml` builds Linux x86_64/aarch64 and macOS arm64 archives and signs them with GitHub artifact attestations (Sigstore); a tag creates a draft release with a Homebrew formula. Release run 43306915013 built all three; `gh attestation verify graft-0.1.0-aarch64-apple-darwin.tar.gz --repo 404khai/graft` succeeds (and fails for another repository), and the binary reports `graft 0.1.0`. Not notarised by Apple (needs the maintainer's Developer ID).
  - Publishing a draft belongs to Actions. A draft is invisible through `/releases/tags/{tag}` (v0.4.0's returned 404 to a token that could not see drafts, while Actions could), so the workflow publishes it: dispatch `Release` on the tag with `publish` true and the release job replaces a draft's assets with that run's, rejects a release that does not carry exactly its six archives and checksums plus the formula, verifies every downloaded archive against its own SHA-256 and the darwin binary as arm64, and only then clears the draft flag. Any failed check leaves the draft a draft, and a draft whose tag is not on the remote is printed with its assets rather than deleted.
  - CI generates a fixture formula and runs `brew audit --strict` for macOS arm64 and both Linux architectures. Homebrew infers the version from the release URLs.
  - Since 0.2.1, both Linux release targets build on Ubuntu 22.04 to support glibc 2.35 and newer (#70).
  - Install in one step with `scripts/install.sh` (checks the archive's SHA-256, installs `graft` and `graftd` into `~/.local/bin`); the README and each release's notes (`packaging/release-notes.sh`) also give a hand snippet that extracts both binaries from the archive's `graft-<version>-<target>/` directory and a `gh release download --pattern` per platform (ADR 0043). CI job `install script` tests both on Linux and macOS.

## Root identity — one repository, one Root

Follow-up from the Astrix field report on 0.2.1 (ADR 0074): the reported case — `graft init` in a `git worktree` of a registered repository accepted as a second Root — did not reproduce on current `main`; ADR 0051 already resolves any checkout sharing a repository's git directory to its existing Root, and the test `a_worktree_of_a_registered_repository_is_that_root` pins it. What did reproduce is the way a second Root is still created: a Root registered from a checkout that is later removed (or moved), which the next registration cannot see, leaving two Roots for one repository. Now: `graft root` prints the repository's git directory as `repository` and lists `second_roots` (other Roots whose path is a checkout of the same repository, or whose path is gone and shares the first commit), `graft root --json`, `graft ls --json` and `graft status --json` carry `root_id` and `second_roots`, `graft root` and `graft ls` warn on stderr, and `graft init` warns when the registration it made has one. `graft forget [<id>|--path P]` (and `graft_forget` over MCP) removes a Root's records under `$GRAFT_HOME` and touches no file, refusing with `root_holds_grafts` while the Root holds a graft that `graft prune` has not cleared. A `git clone --shared` of a repository stays a Root of its own, since its branches can diverge. `graft forget` edits no ref, and needs to edit none: it refuses until `graft prune` has cleared every graft, and prune unpins. Leftovers from a killed prune or integrate are KHA-10. Tests: `a_worktree_of_a_registered_repository_is_that_root`, `a_clone_that_shares_objects_is_a_root_of_its_own`, `an_adopted_worktree_is_a_graft_of_its_root`, `a_root_left_behind_by_a_removed_checkout_is_named_and_warned_about`, `forget_removes_an_empty_roots_records_and_leaves_every_file`, `forget_takes_a_path_or_the_current_directory_and_names_an_unknown_root`, `forget_refuses_a_root_that_holds_grafts`.

## Refusals name what is actually wrong

Follow-up from the MONI-1 field report (0.2.1 via Homebrew): a command run outside a Root and outside a git repository answered "run `graft init` first", which was wrong for four of the five directory states that shared it. Each state now states its own facts and names the one step that fixes it, on the CLI and, with tool names, over MCP (the store refusal carries the facts — a Root the directory can be adopted into, a Root it shares history with, the Roots registered elsewhere — and the CLI words the step, so an MCP message no longer repeats CLI syntax):

- not in a git repository and no Root below it: the directory is named, with the Roots registered elsewhere when there are any — `cd` into one (or `--root`), or `git init` here and then `graft init`. Code `not_a_repository`.
- in a git repository that is not a Root: `graft init`, and that its files stay where they are. Code `not_registered`.
- in a Root whose name no graft has: the name is the problem — `graft ls`, or, when the Root holds no graft at all, `graft new <name>`.
- a checkout that reads a Root's object store (`objects/info/alternates`): `graft adopt <dir>` registers it where it is, and a plain copy of a project already registered as a Root is told that `graft init` makes it a second Root whose grafts can never land in the first.

`graft mcp` started outside a git repository now fails with code `not_a_repository` and a hint naming where to start it. Tests: `a_directory_in_no_repository_names_the_directory`, `a_directory_in_no_repository_names_the_registered_roots`, `a_repository_that_is_not_a_root_names_init`, `a_copy_of_a_root_is_named_as_a_second_root`, `a_checkout_reading_a_roots_objects_is_offered_adopt`, `an_unknown_name_in_an_empty_root_names_graft_new`, `an_unknown_name_beside_other_grafts_points_at_the_list`.
## Pruning needs a branch and a time — and honest space accounting

Follow-up from the MONI-1 field report (0.4.0, macOS APFS): a Root of 46 GB held one 26 GB graft, `try-calendar`, with no way to tell which branch it belonged to or when it was last touched, so nothing made pruning it safe. Most of the answer was already persisted and simply not listed: `graft ls --json` carried `branch` (the graft's own `graft/<name>`, not a landing branch) and `base_ref`, and the integrate queue already recorded a landed graft's target. Now `graft ls` has a BRANCH column — the branch a landed graft landed on (`landing_branch_source: "landed"`), else the branch it was cut from when that ref names a branch (`"base_ref"`) — and a LAST USE column (`3d ago`, the newest of its working tree's mtimes, its newest op log entry for a virtual graft, and its record, with the source in `last_used_source`; the exact instant is `last_used_at`). A column appears only when something is under it, and the first five columns keep their order. `graft doctor` accounts for space per Root without opening (or migrating) any Root: Root's working tree and `.git` as Root's own, graft data (database, delta blobs, layer cache, logs) apart from those, then every graft largest first with the bytes it occupies, the bytes pruning frees and the bytes shared with Root and the layer cache — `--no-space` skips it and `--json` carries `space[]` (ADR 0085). Tests: `ls_names_the_branch_a_graft_lands_on_and_when_it_was_last_used`, `ls_leaves_the_branch_column_out_when_no_graft_has_a_branch`, `ls_names_the_branch_a_landed_graft_landed_on`, `ls_without_disk_says_last_use_came_from_the_record`, `space_names_each_graft_and_what_pruning_would_free`, `space_is_skipped_with_no_space`, and in graft-fs `allocated_covers_the_whole_tree_and_includes_unshared` and `the_newest_write_is_the_youngest_entry`.

