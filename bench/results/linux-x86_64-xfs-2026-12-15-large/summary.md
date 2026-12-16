# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 2.49, 2.62, 2.35 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-15-large --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures tree-100k --backends reflink,fuse --agents 1 --runs 2 --methods graft,worktree,clone-shared` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## tree-100k (100001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 4.20 s ±2% | 4.43 s ±7% | 4.21 s ±2% | 4.21 s ±2% | 61.5 MiB ±0% | 61.5 MiB | 101.0k | 101.0k | 90.5 MiB | 12.5 MiB | 4.34 s ±0% |
| graft-fuse | 1 | 53 ms (±2%, below floor) | 62 ms (±8%, below floor) | 57 ms (±7%, below floor) | 57 ms (±7%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 101.0k | 12.7 MiB | 12.6 MiB | 284 ms ±10% ⚠ |
| worktree | 1 | 7.24 s ±2% | 7.39 s ±3% | 7.24 s ±2% | 7.24 s ±2% | 850.6 MiB ±0% | 850.6 MiB | 101.0k | 101.0k | 415.1 MiB | 4.3 MiB | 5.28 s ±2% |
| clone-shared | 1 | 8.11 s ±1% | 8.25 s ±2% | 8.11 s ±1% | 8.11 s ±1% | 850.7 MiB ±0% | 850.7 MiB | 101.0k | 101.0k | 411.4 MiB | n/a | 4.93 s ±3% |

## Reproducibility

18 of 19 values are within ±10% across 2 runs (1 outside, marked ⚠). 5 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
