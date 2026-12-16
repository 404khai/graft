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
| runs | 2 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 1.08, 1.65, 1.82 |
| command | `/workspace/graft/target/release/graft-bench workloads --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures rust,tree-10k --backends reflink,fuse --runs 2 --samples 3` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## rust

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 18 ms (±55%) | 36 ms (±75%) | 20 ms (±61%) |
| git-diff | 14 ms (±32%) | 17 ms (±55%) | 18 ms (±69%) |
| git-commit | 25 ms (±33%) | 31 ms (±41%) | 27 ms (±59%) |
| rg | 8 ms (±61%) | 14 ms (±18%) | 8 ms (±30%) |
| find | 10 ms (±75%) | 25 ms (±22%) | 6 ms (±32%) |
| ls-R | 23 ms (±34%) | 23 ms (±3%) | 12 ms (±5%) |
| write-10k-small | 251 ms ±5% | 12.19 s ±2% | 251 ms ±6% |
| write-1gib | 2.48 s ±8% | 3.32 s ±13% ⚠ | 2.65 s ±6% |
| cargo-build-cold | 489 ms ±8% | 1.24 s ±11% ⚠ | 467 ms ±10% |
| cargo-test | 736 ms ±14% ⚠ | 933 ms ±15% ⚠ | 804 ms ±21% ⚠ |
| graft-status | 14 ms (±3%) | 161 ms ±16% ⚠ | — |
| graft-diff | 9 ms (±2%) | 155 ms ±8% | — |
| graft-radar | 8 ms (±23%) | 148 ms ±3% | — |
| graft-ls | 15 ms (±8%) | 160 ms ±10% | — |

## tree-10k

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| git-status | 43 ms (±45%) | 51 ms (±3%) | 37 ms (±38%) |
| git-diff | 40 ms (±19%) | 30 ms (±2%) | 36 ms (±40%) |
| git-commit | 52 ms (±53%) | 70 ms (±43%) | 60 ms (±3%) |
| rg | 36 ms (±1%) | 162 ms ±0% | 38 ms (±13%) |
| find | 8 ms (±6%) | 27 ms (±9%) | 8 ms (±5%) |
| ls-R | 69 ms (±4%) | 73 ms (±25%) | 69 ms (±6%) |
| write-10k-small | 259 ms ±7% | 11.71 s ±25% ⚠ | 245 ms ±3% |
| write-1gib | 2.58 s ±3% | 3.72 s ±9% | 2.65 s ±15% ⚠ |
| graft-status | 50 ms (±21%) | 9 ms (±3%) | — |
| graft-diff | 31 ms (±5%) | 9 ms (±12%) | — |
| graft-radar | 27 ms (±1%) | 9 ms (±48%) | — |
| graft-ls | 56 ms (±14%) | 12 ms (±3%) | — |

## Reproducibility

15 of 23 values are within ±10% across 2 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
