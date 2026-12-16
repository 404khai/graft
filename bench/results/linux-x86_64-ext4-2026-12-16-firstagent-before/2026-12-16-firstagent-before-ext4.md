# Graft vs git worktrees: firstagent-before-ext4, 2026-12-16

Machine-readable data: [`2026-12-16-firstagent-before-ext4.json`](2026-12-16-firstagent-before-ext4.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| load average at start | 1.33, 1.58, 1.64 |
| command | `/tmp/graft-before/target/release/graft-bench run --graft /tmp/graft-before/target/release/graft --work /tmp/fs/mnt/ext4/work/bench --out /tmp/graft-before/bench/results/firstagent-before-ext4 --machine  --fixtures small,tree-10k --agents 1,4 --methods graft,worktree --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 482 ms ±5% | 521 ms ±11% ⚠ | 641 ms ±9% | 641 ms ±9% | 7.7 MiB ±0% | 7.7 MiB | 1252 | 1261 | 106.2 MiB | 12.6 MiB | 67 ms (±22%, below floor) |
| graft | 4 | 59 ms (±8%, below floor) | 500 ms ±22% ⚠ | 592 ms ±11% ⚠ | 206 ms ±7% | 29.6 MiB ±0% | 7.4 MiB | 4687 | 4689 | 102.6 MiB | 12.6 MiB | 47 ms (±38%, below floor) |
| worktree | 1 | 121 ms ±17% ⚠ | 153 ms ±28% ⚠ | 602 ms ±16% ⚠ | 602 ms ±16% ⚠ | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.4 MiB | 4.5 MiB | 75 ms (±24%, below floor) |
| worktree | 4 | 119 ms ±12% ⚠ | 134 ms ±7% | 652 ms ±5% | 561 ms ±13% ⚠ | 29.1 MiB ±0% | 7.3 MiB | 4549 | 4512 | 5.3 MiB | 4.3 MiB | 65 ms (±12%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 191 ms ±5% | 199 ms ±5% | 192 ms ±4% | 192 ms ±4% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 22.9 MiB | 12.8 MiB | 311 ms ±7% |
| graft | 4 | 144 ms ±9% | 198 ms ±5% | 196 ms ±4% | 143 ms ±8% | 320.9 MiB ±0% | 80.2 MiB | 40.5k | 40.5k | 22.8 MiB | 12.7 MiB | 292 ms ±1% |
| worktree | 1 | 722 ms ±7% | 740 ms ±6% | 723 ms ±7% | 723 ms ±7% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 46.4 MiB | 4.3 MiB | 328 ms ±6% |
| worktree | 4 | 670 ms ±4% | 736 ms ±8% | 705 ms ±4% | 669 ms ±4% | 320.8 MiB ±0% | 80.2 MiB | 40.5k | 40.4k | 46.4 MiB | 4.3 MiB | 323 ms ±8% |

## Reproducibility

34 of 43 values are within ±10% across 3 runs (9 outside, marked ⚠). 5 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
