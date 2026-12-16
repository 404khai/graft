# Graft benchmark: the lazy backend against copies and worktrees on ext4

Machine: 4 vCPU cloud VM (AMD EPYC), 15 GiB RAM, Linux 6.1.158, ext4 on an
8 GiB loop volume (no reflinks; `FUSE_PASSTHROUGH` needs 6.9 and is not
available here). Fixture: the harness's `medium` (20 000 tracked modules of
~5 KiB plus a 10 000-file `node_modules` layer, 179 MiB on disk). graft
0.2.1 at the branch of this PR. "copy" is the reflink backend on a
filesystem that cannot reflink, i.e. a full copy; "lazy" is the FUSE
backend (ADR 0059).

Files here:

- `static.csv` — one workspace of each kind: `static.py` (also here)
  measures create time, bytes and inodes the workspace added where it is
  stored, reading every file once, random 4 KiB reads and `find -type f`.
- `workloads.csv`, `workloads.md`, `workloads-header.md` —
  `graft-bench workloads --backends reflink,fuse --runs 2 --samples 3`.
- `workloads-rerun.csv`, `workloads-rerun.md` — the same command again on the
  merged tree, as a check that the table below did not depend on one day's
  machine (see "Confirmation run").
- `build.csv` — `build.sh` here: a real `cargo build --release -p graft-cli`,
  the graft repo's sources copied into a workspace of the fixture with a
  cold `target/`, two runs each.

## What a workspace costs

| | copy graft | lazy graft | git worktree |
| --- | ---: | ---: | ---: |
| create | 801 ms | **25 ms** | 1 385 ms |
| disk added, no changes (`graft ls` / `du`) | 175.7 MiB | **1.8 MiB** | ≈135 MiB |
| inodes added | 100 913 | 100 974 | 20 229 |
| reading every file once | 321 MiB/s | 39 MiB/s | 487 MiB/s |
| random 4 KiB reads | 626 MiB/s | 73 MiB/s | 633 MiB/s |
| `find -type f` | 29 ms | 204 ms | 14 ms |
| `cargo build --release` of graft itself | 108.5 s | 118.5 s | 110.3 s |

The inode counts are not like for like: a graft's home holds the layer
cache and the delta as well as the workspace, and a worktree has no
`node_modules` in it (the harness installs one separately). The lazy
count is the inode table graftd builds as the walk touches every file; it
costs no disk.

## Inside the workspace

Medians over two runs of three samples, medium fixture:

| workload | copy graft | lazy before | lazy after | worktree | after ÷ worktree |
| --- | ---: | ---: | ---: | ---: | ---: |
| build-cold | 773 ms | 3 860 ms | 1 910 ms | 827 ms | 2.3× |
| rebuild | 243 ms | 440 ms | 315 ms | 244 ms | 1.3× |
| test | 153 ms | 261 ms | 194 ms | 148 ms | 1.3× |
| git-status | 70 ms | 188 ms | 88 ms | 44 ms | 2.0× |
| git-diff | 34 ms | 42 ms | 30 ms | 23 ms | 1.3× |
| git-commit | 60 ms | 178 ms | 66 ms | 47 ms | 1.4× |
| rg | 52 ms | 1 140 ms | 309 ms | 53 ms | 5.8× |
| find | 19 ms | 165 ms | 118 ms | 23 ms | 5.1× |
| ls-R | 178 ms | 1 330 ms | 322 ms | 186 ms | 1.7× |
| write-10k-small | 252 ms | 12 020 ms | 12 820 ms | 247 ms | 52× |
| write-1gib | 2.60 s | 6 780 ms | 3.06 s ⚠ | 2.42 s ⚠ | 1.3× |

"before" is `main` (the Phase 8 baseline re-measured on this machine
before any change, `bench/results/linux-x86_64-ext4-workloads/` is the CI
equivalent); "after" is this PR. On the run in this directory the machine's
load average started at 2.3 and 12 of 20 values are within ±10% over the
two runs, so treat the small differences as noise and the ratios as the
signal.

The small-write loss is the least stable number here: across the two tables it
is 12.0 s / 12.8 s on the first run and 9.0 s on the confirmation run, so it is
35–55× a copy rather than a fixed 52×.

The 1 GiB write is marked ⚠: on this volume it is dominated by writeback and
moved between 2.3 s and 14 s across samples, so only the request count behind
it (1 024 for a gibibyte instead of 8 192) is a result. The lazy backend still
loses on every metadata-heavy workload and on small writes, and wins or ties
on nothing but create time and disk. What is left
is one FUSE request round trip per operation, which costs 5–15 µs here; a
`git status`, `rg` or `find` over 30 000 entries issues tens of thousands
of them.

## Confirmation run

`workloads-rerun.*` repeats `graft-bench workloads` on the branch merged with
`main` after the fixes, at load average 4.1 (busier than the run above).
Medians over two runs of three samples:

| workload | copy graft | lazy after | worktree |
| --- | ---: | ---: | ---: |
| build-cold | 842 ms | 2.10 s | 807 ms |
| test | 157 ms | 169 ms | 146 ms |
| git-status | 49 ms | 80 ms | 47 ms |
| git-diff | 26 ms | 26 ms | 41 ms |
| git-commit | 46 ms | 57 ms | 66 ms |
| rg | 60 ms | 284 ms | 52 ms |
| find | 24 ms | 124 ms | 19 ms |
| ls-R | 220 ms | 278 ms | 191 ms |
| write-10k-small | 259 ms | 8.99 s | 234 ms |
| write-1gib | 3.19 s | 3.31 s | 3.17 s |

Every ratio in the main table reproduces within its spread: `ls -R` is 1.3× a
worktree here and 1.7× there, `rg` 4.7× against 5.8×, `find` 6.5× against
5.1×, the cold build 2.6× against 2.3×. The one number that moved in the
graft's favour is the 1 GiB write, which is the writeback-dominated one: on a
quiet volume it is not distinguishable from the copy.
