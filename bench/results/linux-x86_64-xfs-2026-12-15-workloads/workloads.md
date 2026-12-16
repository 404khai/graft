# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 1 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 1.37, 1.81, 2.20 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-15-workloads --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures rust,tree-10k --runs 1 --samples 3 --methods graft,worktree --backends reflink,fuse` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## rust

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |\n| git-status | 19 ms (±34%) | 40 ms (±30%) | 13 ms (±21%) |
| git-diff | 19 ms (±29%) | 20 ms (±39%) | 9 ms (±32%) |
| git-commit | 21 ms (±76%) | 37 ms (±2%) | 19 ms (±24%) |
| rg | 8 ms (±34%) | 16 ms (±3%) | 7 ms (±24%) |
| find | 11 ms (±32%) | 17 ms (±7%) | 5 ms (±7%) |
| ls-R | 22 ms (±21%) | 50 ms (±1%) | 11 ms (±3%) |
| write-10k-small | 245 ms (±9%) | 16.31 s (±45%) | 242 ms (±6%) |
| write-1gib | 3.67 s (±283%) | 3.43 s (±140%) | 1.49 s (±51%) |
| cargo-build-cold | 441 ms (±5%) | 1.36 s (±8%) | 425 ms (±6%) |
| cargo-test | 798 ms (±8%) | 1.03 s (±22%) | 655 ms (±4%) |
| graft-status | 14 ms (±53%) | 195 ms (±17%) | — |
| graft-diff | 13 ms (±29%) | 163 ms (±9%) | — |
| graft-radar | 14 ms (±12%) | 172 ms (±12%) | — |
| graft-ls | 19 ms (±24%) | 179 ms (±3%) | — |

## tree-10k

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |\n| git-status | 32 ms (±8%) | 42 ms (±26%) | 42 ms (±15%) |
| git-diff | 29 ms (±23%) | 25 ms (±7%) | 40 ms (±14%) |
| git-commit | 56 ms (±19%) | 54 ms (±45%) | 55 ms (±29%) |
| rg | 34 ms (±6%) | 185 ms (±27%) | 36 ms (±3%) |
| find | 6 ms (±31%) | 17 ms (±3%) | 6 ms (±8%) |
| ls-R | 59 ms (±1%) | 367 ms (±7%) | 60 ms (±5%) |
| write-10k-small | 264 ms (±31%) | 17.21 s (±14%) | 258 ms (±22%) |
| write-1gib | 1.94 s (±11%) | 3.64 s (±14%) | 2.02 s (±26%) |
| graft-status | 65 ms (±9%) | 9 ms (±40%) | — |
| graft-diff | 43 ms (±7%) | 8 ms (±14%) | — |
| graft-radar | 30 ms (±12%) | 8 ms (±28%) | — |
| graft-ls | 47 ms (±13%) | 10 ms (±25%) | — |

## Reproducibility

Single run: spreads in parentheses are the range of that run's samples.
