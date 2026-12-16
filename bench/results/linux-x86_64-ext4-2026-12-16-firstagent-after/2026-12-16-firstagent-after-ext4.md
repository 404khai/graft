# Graft vs git worktrees: firstagent-after-ext4, 2026-12-16

Machine-readable data: [`2026-12-16-firstagent-after-ext4.json`](2026-12-16-firstagent-after-ext4.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Create matrix: time, disk, inodes and peak RSS

### # Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | unspecified |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 3.58, 1.89, 1.63 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /tmp/fs/mnt/ext4/work/bench --out /workspace/graft/bench/results/firstagent-after-ext4 --machine  --fixtures small,tree-10k --agents 1,4 --methods graft,worktree --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 448 ms ±12% ⚠ | 486 ms ±16% ⚠ | 589 ms ±7% | 589 ms ±7% | 7.7 MiB ±0% | 7.7 MiB | 1252 | 1261 | 103.7 MiB | 12.6 MiB | 69 ms (±5%, below floor) |
| graft | 4 | 56 ms (±17%, below floor) | 502 ms ±10% ⚠ | 607 ms ±14% ⚠ | 191 ms ±8% | 29.6 MiB ±0% | 7.4 MiB | 4687 | 4689 | 103.0 MiB | 12.6 MiB | 48 ms (±43%, below floor) |
| worktree | 1 | 126 ms ±26% ⚠ | 146 ms ±24% ⚠ | 629 ms ±16% ⚠ | 629 ms ±16% ⚠ | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.5 MiB | 4.4 MiB | 80 ms (±12%, below floor) |
| worktree | 4 | 116 ms ±11% ⚠ | 148 ms ±5% | 644 ms ±16% ⚠ | 593 ms ±6% | 29.1 MiB ±0% | 7.3 MiB | 4549 | 4512 | 5.4 MiB | 4.3 MiB | 72 ms (±36%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 188 ms ±11% ⚠ | 195 ms ±4% | 188 ms ±11% ⚠ | 188 ms ±11% ⚠ | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 19.1 MiB | 12.8 MiB | 304 ms ±4% |
| graft | 4 | 144 ms ±11% ⚠ | 183 ms ±9% | 180 ms ±6% | 142 ms ±7% | 320.9 MiB ±0% | 80.2 MiB | 40.5k | 40.5k | 19.2 MiB | 12.9 MiB | 289 ms ±0% |
| worktree | 1 | 701 ms ±3% | 726 ms ±3% | 702 ms ±3% | 702 ms ±3% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 46.3 MiB | 4.3 MiB | 323 ms ±2% |
| worktree | 4 | 683 ms ±3% | 740 ms ±8% | 727 ms ±5% | 668 ms ±3% | 320.8 MiB ±0% | 80.2 MiB | 40.5k | 40.4k | 46.5 MiB | 4.4 MiB | 319 ms ±4% |

## Reproducibility

29 of 43 values are within ±10% across 3 runs (14 outside, marked ⚠). 5 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
