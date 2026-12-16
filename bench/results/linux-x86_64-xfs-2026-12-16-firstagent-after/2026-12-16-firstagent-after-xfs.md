# Graft vs git worktrees: firstagent-after-xfs, 2026-12-16

Machine-readable data: [`2026-12-16-firstagent-after-xfs.json`](2026-12-16-firstagent-after-xfs.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Create matrix: time, disk, inodes and peak RSS

### # Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | unspecified |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 1.06, 1.18, 1.45 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /tmp/fs/mnt/xfs/work/bench --out /workspace/graft/bench/results/firstagent-after-xfs --machine  --fixtures small,tree-10k --agents 1,4 --methods graft,worktree --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 502 ms ±0% | 534 ms ±5% | 657 ms ±4% | 657 ms ±4% | 900.0 KiB (±4%, below floor) | 900.0 KiB | 1252 | 1260 | 94.5 MiB | 12.7 MiB | 69 ms (±12%, below floor) |
| graft | 4 | 77 ms (±16%, below floor) | 499 ms ±25% ⚠ | 669 ms ±16% ⚠ | 221 ms ±10% ⚠ | 3.1 MiB ±0% | 796.0 KiB | 4687 | 4688 | 103.2 MiB | 12.6 MiB | 59 ms (±29%, below floor) |
| worktree | 1 | 117 ms ±8% | 138 ms ±23% ⚠ | 609 ms ±12% ⚠ | 609 ms ±12% ⚠ | 7.6 MiB ±1% | 7.6 MiB | 1138 | 1128 | 5.5 MiB | 4.4 MiB | 82 ms (±18%, below floor) |
| worktree | 4 | 113 ms ±18% ⚠ | 153 ms ±32% ⚠ | 630 ms ±19% ⚠ | 570 ms ±12% ⚠ | 31.0 MiB ±0% | 7.7 MiB | 4549 | 4512 | 5.5 MiB | 4.4 MiB | 76 ms (±19%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 262 ms ±6% | 275 ms ±3% | 263 ms ±6% | 263 ms ±6% | 6.0 MiB ±1% | 6.0 MiB | 10.1k | 10.1k | 18.9 MiB | 12.8 MiB | 415 ms ±5% |
| graft | 4 | 225 ms ±15% ⚠ | 281 ms ±4% | 269 ms ±9% | 221 ms ±15% ⚠ | 24.6 MiB ±0% | 6.2 MiB | 40.5k | 40.5k | 19.1 MiB | 12.8 MiB | 422 ms ±7% |
| worktree | 1 | 686 ms ±2% | 727 ms ±7% | 688 ms ±2% | 688 ms ±2% | 84.9 MiB ±0% | 84.9 MiB | 10.1k | 10.1k | 46.4 MiB | 4.4 MiB | 498 ms ±0% |
| worktree | 4 | 665 ms ±3% | 713 ms ±14% ⚠ | 660 ms ±15% ⚠ | 671 ms ±4% | 340.3 MiB ±0% | 85.1 MiB | 40.5k | 40.4k | 46.4 MiB | 4.4 MiB | 507 ms ±2% |

## Reproducibility

28 of 42 values are within ±10% across 3 runs (14 outside, marked ⚠). 6 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
