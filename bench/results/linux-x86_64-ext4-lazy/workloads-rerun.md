# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | unspecified |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 4.07, 2.50, 1.50 |
| command | `./target/release/graft-bench workloads --graft ./target/release/graft --work /mnt/gbench/work/v2 --out /tmp/wl2 --fixtures medium --backends reflink,fuse --runs 2 --samples 3` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## medium

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |\n| build-cold | 842 ms ±8% | 2.10 s ±7% | 807 ms ±9% |
| rebuild | 261 ms ±8% | 305 ms ±0% | 274 ms ±30% ⚠ |
| test | 157 ms ±6% | 169 ms ±4% | 146 ms ±0% |
| git-status | 49 ms (±0%) | 80 ms (±0%) | 47 ms (±26%) |
| git-diff | 26 ms (±7%) | 26 ms (±1%) | 41 ms (±6%) |
| git-commit | 46 ms (±16%) | 57 ms (±8%) | 66 ms (±13%) |
| rg | 60 ms (±3%) | 284 ms ±0% | 52 ms (±3%) |
| find | 24 ms (±35%) | 124 ms ±0% | 19 ms (±0%) |
| ls-R | 220 ms ±16% ⚠ | 278 ms ±5% | 191 ms ±1% |
| write-10k-small | 259 ms ±8% | 8.99 s ±0% | 234 ms ±8% |
| write-1gib | 3.19 s ±52% ⚠ | 3.31 s ±37% ⚠ | 3.17 s ±80% ⚠ |
| graft-status | 69 ms (±8%) | 84 ms (±3%) | — |
| graft-diff | 39 ms (±1%) | 78 ms (±4%) | — |
| graft-radar | 36 ms (±11%) | 79 ms (±14%) | — |
| graft-ls | 123 ms ±6% | 89 ms (±1%) | — |

## Reproducibility

16 of 21 values are within ±10% across 2 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
