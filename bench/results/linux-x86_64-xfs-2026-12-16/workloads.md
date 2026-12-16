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

## medium

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| build-cold | 812 ms ±5% | 1.78 s ±5% | 911 ms ±13% ⚠ |
| rebuild | 277 ms ±23% ⚠ | 353 ms ±13% ⚠ | 278 ms ±13% ⚠ |
| test | 180 ms ±7% | 203 ms ±25% ⚠ | 193 ms ±4% |
| git-status | 48 ms (±45%) | 87 ms (±9%) | 45 ms (±14%) |
| git-diff | 30 ms (±8%) | 31 ms (±10%) | 31 ms (±7%) |
| git-commit | 68 ms (±29%) | 62 ms (±16%) | 50 ms (±9%) |
| rg | 61 ms (±19%) | 291 ms ±7% | 70 ms (±16%) |
| find | 15 ms (±7%) | 131 ms ±59% ⚠ | 18 ms (±18%) |
| ls-R | 204 ms ±0% | 427 ms ±22% ⚠ | 224 ms ±23% ⚠ |
| write-10k-small | 265 ms ±4% | 5.39 s ±25% ⚠ | 276 ms ±12% ⚠ |
| write-1gib | 1.45 s ±16% ⚠ | 2.86 s ±10% | 1.59 s ±17% ⚠ |
| graft-status | 74 ms (±19%) | 92 ms (±22%) | — |
| graft-diff | 43 ms (±14%) | 102 ms ±24% ⚠ | — |
| graft-radar | 40 ms (±12%) | 103 ms ±27% ⚠ | — |
| graft-ls | 161 ms ±14% ⚠ | 98 ms (±26%) | — |

## rust

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 17 ms (±26%) | 25 ms (±82%) | 14 ms (±61%) |
| git-diff | 13 ms (±27%) | 18 ms (±38%) | 13 ms (±72%) |
| git-commit | 26 ms (±31%) | 31 ms (±18%) | 20 ms (±81%) |
| rg | 8 ms (±49%) | 12 ms (±15%) | 7 ms (±53%) |
| find | 7 ms (±83%) | 19 ms (±25%) | 7 ms (±101%) |
| ls-R | 13 ms (±21%) | 17 ms (±30%) | 12 ms (±7%) |
| write-10k-small | 267 ms ±11% ⚠ | 5.80 s ±8% | 266 ms ±21% ⚠ |
| write-1gib | 1.48 s ±9% | 2.84 s ±20% ⚠ | 1.54 s ±16% ⚠ |
| cargo-build-cold | 511 ms ±11% ⚠ | 1.02 s ±12% ⚠ | 468 ms ±6% |
| cargo-test | 717 ms ±12% ⚠ | 882 ms ±27% ⚠ | 803 ms ±27% ⚠ |
| graft-status | 14 ms (±46%) | 166 ms ±7% | — |
| graft-diff | 13 ms (±42%) | 160 ms ±19% ⚠ | — |
| graft-radar | 11 ms (±56%) | 146 ms ±8% | — |
| graft-ls | 17 ms (±30%) | 151 ms ±16% ⚠ | — |

## tree-10k

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 41 ms (±50%) | 49 ms (±21%) | 41 ms (±147%) |
| git-diff | 38 ms (±25%) | 28 ms (±19%) | 27 ms (±16%) |
| git-commit | 63 ms (±16%) | 50 ms (±32%) | 45 ms (±54%) |
| rg | 38 ms (±24%) | 149 ms ±10% | 40 ms (±16%) |
| find | 6 ms (±56%) | 23 ms (±12%) | 6 ms (±51%) |
| ls-R | 70 ms (±6%) | 72 ms (±13%) | 67 ms (±10%) |
| write-10k-small | 301 ms ±14% ⚠ | 4.77 s ±27% ⚠ | 266 ms ±4% |
| write-1gib | 1.38 s ±10% ⚠ | 2.72 s ±22% ⚠ | 1.48 s ±11% ⚠ |
| graft-status | 48 ms (±10%) | 7 ms (±28%) | — |
| graft-diff | 36 ms (±12%) | 7 ms (±12%) | — |
| graft-radar | 27 ms (±22%) | 7 ms (±19%) | — |
| graft-ls | 57 ms (±7%) | 11 ms (±48%) | — |

## Reproducibility

15 of 46 values are within ±10% across 3 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
