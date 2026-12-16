# Graft vs git worktrees: firstagent-before-xfs, 2026-12-16

Machine-readable data: [`2026-12-16-firstagent-before-xfs.json`](2026-12-16-firstagent-before-xfs.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| load average at start | 3.53, 2.08, 1.79 |
| command | `/tmp/graft-before/target/release/graft-bench run --graft /tmp/graft-before/target/release/graft --work /tmp/fs/mnt/xfs/work/bench --out /tmp/graft-before/bench/results/firstagent-before-xfs --machine  --fixtures small,tree-10k --agents 1,4 --methods graft,worktree --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 473 ms ±7% | 498 ms ±5% | 614 ms ±4% | 614 ms ±4% | 932.0 KiB (±3%, below floor) | 932.0 KiB | 1252 | 1260 | 103.1 MiB | 12.5 MiB | 69 ms (±14%, below floor) |
| graft | 4 | 53 ms (±57%, below floor) | 495 ms ±19% ⚠ | 615 ms ±14% ⚠ | 198 ms ±15% ⚠ | 3.1 MiB ±0% | 796.0 KiB | 4687 | 4688 | 102.9 MiB | 12.4 MiB | 56 ms (±21%, below floor) |
| worktree | 1 | 122 ms ±6% | 142 ms ±18% ⚠ | 583 ms ±4% | 583 ms ±4% | 7.6 MiB ±1% | 7.6 MiB | 1138 | 1128 | 5.4 MiB | 4.5 MiB | 83 ms (±4%, below floor) |
| worktree | 4 | 90 ms (±28%, below floor) | 138 ms ±18% ⚠ | 605 ms ±9% | 578 ms ±7% | 31.0 MiB ±0% | 7.7 MiB | 4549 | 4512 | 5.3 MiB | 4.4 MiB | 68 ms (±9%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 279 ms ±2% | 283 ms ±6% | 280 ms ±2% | 280 ms ±2% | 6.0 MiB ±1% | 6.0 MiB | 10.1k | 10.1k | 22.9 MiB | 12.8 MiB | 431 ms ±2% |
| graft | 4 | 266 ms ±8% | 286 ms ±13% ⚠ | 277 ms ±12% ⚠ | 264 ms ±9% | 24.6 MiB ±0% | 6.2 MiB | 40.5k | 40.5k | 22.6 MiB | 12.7 MiB | 421 ms ±0% |
| worktree | 1 | 674 ms ±4% | 730 ms ±7% | 675 ms ±4% | 675 ms ±4% | 84.9 MiB ±0% | 84.9 MiB | 10.1k | 10.1k | 46.4 MiB | 4.4 MiB | 493 ms ±4% |
| worktree | 4 | 655 ms ±4% | 700 ms ±5% | 681 ms ±10% | 654 ms ±4% | 340.3 MiB ±0% | 85.1 MiB | 40.5k | 40.4k | 46.4 MiB | 4.4 MiB | 501 ms ±7% |

## Reproducibility

34 of 41 values are within ±10% across 3 runs (7 outside, marked ⚠). 7 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
