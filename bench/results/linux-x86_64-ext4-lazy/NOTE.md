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

The 1 GiB write is marked ⚠: on this volume it is dominated by writeback and
moved between 2.3 s and 14 s across samples, so only the request count behind
it (1 024 for a gibibyte instead of 8 192) is a result. The lazy backend still
loses on every metadata-heavy workload and on small writes, and wins or ties
on nothing but create time and disk. What is left
is one FUSE request round trip per operation, which costs 5–15 µs here; a
`git status`, `rg` or `find` over 30 000 entries issues tens of thousands
of them.
