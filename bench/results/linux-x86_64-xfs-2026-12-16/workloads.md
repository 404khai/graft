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
| runs | 2 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 2.02, 1.84, 1.95 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures rust,tree-10k --backends reflink,fuse --runs 2 --samples 3` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## rust

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 15 ms (±3%) | 27 ms (±34%) | 19 ms (±66%) |
| git-diff | 14 ms (±7%) | 18 ms (±67%) | 17 ms (±73%) |
| git-commit | 31 ms (±28%) | 31 ms (±33%) | 27 ms (±69%) |
| rg | 10 ms (±11%) | 13 ms (±28%) | 7 ms (±22%) |
| find | 7 ms (±52%) | 25 ms (±4%) | 9 ms (±60%) |
| ls-R | 12 ms (±1%) | 22 ms (±0%) | 14 ms (±28%) |
| write-10k-small | 252 ms ±2% | 11.08 s ±17% ⚠ | 273 ms ±2% |
| write-1gib | 1.48 s ±7% | 2.85 s ±45% ⚠ | 1.59 s ±36% ⚠ |
| cargo-build-cold | 467 ms ±11% ⚠ | 1.24 s ±1% | 484 ms ±1% |
| cargo-test | 791 ms ±4% | 1.03 s ±32% ⚠ | 827 ms ±24% ⚠ |
| graft-status | 20 ms (±56%) | 143 ms ±2% | — |
| graft-diff | 14 ms (±61%) | 170 ms ±5% | — |
| graft-radar | 12 ms (±63%) | 167 ms ±8% | — |
| graft-ls | 17 ms (±21%) | 151 ms ±2% | — |

## tree-10k

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 34 ms (±7%) | 46 ms (±6%) | 41 ms (±21%) |
| git-diff | 26 ms (±1%) | 27 ms (±34%) | 27 ms (±2%) |
| git-commit | 53 ms (±63%) | 51 ms (±1%) | 45 ms (±19%) |
| rg | 38 ms (±6%) | 150 ms ±6% | 41 ms (±10%) |
| find | 6 ms (±2%) | 24 ms (±8%) | 6 ms (±9%) |
| ls-R | 69 ms (±4%) | 77 ms (±18%) | 73 ms (±13%) |
| write-10k-small | 269 ms ±7% | 10.71 s ±2% | 254 ms ±5% |
| write-1gib | 1.43 s ±0% | 3.87 s ±30% ⚠ | 2.24 s ±17% ⚠ |
| graft-status | 49 ms (±21%) | 7 ms (±0%) | — |
| graft-diff | 35 ms (±22%) | 8 ms (±24%) | — |
| graft-radar | 24 ms (±16%) | 5 ms (±7%) | — |
| graft-ls | 57 ms (±7%) | 9 ms (±15%) | — |

## Reproducibility

15 of 23 values are within ±10% across 2 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
