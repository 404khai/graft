# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (a fresh workspace per method each run); 5 timed samples per workload after one discarded warm-up |
| load average at start | 1.75, 2.41, 2.35 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc --fixtures medium,rust,tree-10k --backends reflink,fuse --runs 3 --samples 5` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.
