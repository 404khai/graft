# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (a fresh workspace per method each run); 5 timed samples per workload after one discarded warm-up |
| load average at start | 1.57, 1.70, 1.94 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc --backends reflink,fuse --runs 3 --samples 5` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## medium

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| build-cold | 925 ms ±1% | 1.93 s ±4% | 910 ms ±5% |
| rebuild | 268 ms ±10% | 346 ms ±16% ⚠ | 262 ms ±5% |
| test | 180 ms ±4% | 206 ms ±22% ⚠ | 210 ms ±25% ⚠ |
| git-status | 58 ms (±24%) | 85 ms (±14%) | 80 ms (±42%) |
| git-diff | 28 ms (±76%) | 33 ms (±23%) | 44 ms (±44%) |
| git-commit | 67 ms (±60%) | 67 ms (±9%) | 65 ms (±58%) |
| rg | 59 ms (±11%) | 289 ms ±5% | 57 ms (±12%) |
| find | 21 ms (±7%) | 142 ms ±30% ⚠ | 21 ms (±15%) |
| ls-R | 234 ms ±14% ⚠ | 448 ms ±33% ⚠ | 212 ms ±6% |
| write-10k-small | 257 ms ±5% | 5.41 s ±14% ⚠ | 247 ms ±5% |
| write-1gib | 2.67 s ±8% | 4.52 s ±9% | 2.76 s ±4% |
| graft-status | 77 ms (±5%) | 105 ms ±14% ⚠ | — |
| graft-diff | 43 ms (±4%) | 108 ms ±10% ⚠ | — |
| graft-radar | 43 ms (±8%) | 104 ms ±8% | — |
| graft-ls | 136 ms ±3% | 110 ms ±17% ⚠ | — |

## Reproducibility

15 of 25 values are within ±10% across 3 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
