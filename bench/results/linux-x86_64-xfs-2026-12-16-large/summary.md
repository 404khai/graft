# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 1.64, 1.73, 1.86 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16-large --machine 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc --fixtures tree-100k --backends reflink,fuse --agents 1 --runs 2 --methods graft,worktree,clone-shared` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## tree-100k (100001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 2.37 s ±3% | 2.63 s ±0% | 2.37 s ±3% | 2.37 s ±3% | 61.6 MiB ±0% | 61.6 MiB | 101.0k | 101.0k | 65.0 MiB | 13.1 MiB | 4.70 s ±8% |
| graft-fuse | 1 | 50 ms (±33%, below floor) | 60 ms (±17%, below floor) | 55 ms (±22%, below floor) | 55 ms (±22%, below floor) | 64.0 KiB (±0%, below floor) | 64.0 KiB | 7 | 101.0k | 13.1 MiB | 12.7 MiB | 317 ms ±6% |
| worktree | 1 | 7.36 s ±1% | 7.53 s ±3% | 7.36 s ±1% | 7.36 s ±1% | 850.7 MiB ±0% | 850.7 MiB | 101.0k | 101.0k | 415.1 MiB | 4.4 MiB | 5.37 s ±1% |
| clone-shared | 1 | 8.25 s ±2% | 8.48 s ±1% | 8.25 s ±2% | 8.25 s ±2% | 850.7 MiB ±0% | 850.7 MiB | 101.0k | 101.0k | 411.4 MiB | n/a | 5.00 s ±1% |

## Reproducibility

19 of 19 values are within ±10% across 2 runs (0 outside, marked ⚠). 5 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
