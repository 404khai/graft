# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 1 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 1.88, 1.96, 2.18 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-15-workloads --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures rust,tree-10k --runs 1 --samples 3 --methods graft,worktree --backends reflink` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## rust

| workload | graft | worktree |
| --- | ---: | ---: |\n| git-status | 21 ms (±38%) | 24 ms (±10%) |
| git-diff | 21 ms (±10%) | 20 ms (±13%) |
| git-commit | 35 ms (±32%) | 32 ms (±22%) |
| rg | 8 ms (±2%) | 10 ms (±14%) |
| find | 8 ms (±7%) | 8 ms (±1%) |
| ls-R | 16 ms (±44%) | 26 ms (±14%) |
| write-10k-small | 240 ms (±3%) | 241 ms (±14%) |
| write-1gib | 4.67 s (±84%) | 2.63 s (±62%) |
| cargo-build-cold | 461 ms (±4%) | 455 ms (±6%) |
| cargo-test | 872 ms (±9%) | 900 ms (±13%) |
| graft-status | 22 ms (±8%) | — |
| graft-diff | 16 ms (±28%) | — |
| graft-radar | 12 ms (±17%) | — |
| graft-ls | 21 ms (±20%) | — |

## tree-10k

| workload | graft | worktree |
| --- | ---: | ---: |\n| git-status | 54 ms (±13%) | 49 ms (±60%) |
| git-diff | 39 ms (±20%) | 38 ms (±21%) |
| git-commit | 72 ms (±7%) | 66 ms (±6%) |
| rg | 35 ms (±19%) | 34 ms (±23%) |
| find | 8 ms (±5%) | 8 ms (±6%) |
| ls-R | 61 ms (±4%) | 61 ms (±50%) |
| write-10k-small | 241 ms (±20%) | 233 ms (±2%) |
| write-1gib | 2.67 s (±24%) | 2.83 s (±23%) |
| graft-status | 67 ms (±19%) | — |
| graft-diff | 45 ms (±33%) | — |
| graft-radar | 25 ms (±29%) | — |
| graft-ls | 51 ms (±2%) | — |

## Reproducibility

Single run: spreads in parentheses are the range of that run's samples.
