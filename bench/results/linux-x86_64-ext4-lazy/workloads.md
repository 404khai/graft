# Graft benchmark: workloads inside grafts vs git worktrees

| | |
| --- | --- |
| machine | capy cloud 4vCPU ext4 loop |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (a fresh workspace per method each run); 3 timed samples per workload after one discarded warm-up |
| load average at start | 2.16, 3.57, 3.51 |
| command | `./target/release/graft-bench workloads --graft ./target/release/graft --work /mnt/gbench/work/bench5 --out /tmp/final-workloads --fixtures medium --backends reflink,fuse --runs 2 --samples 3 --machine capy cloud 4vCPU ext4 loop` |

Each run creates one ready workspace per method (setup not timed: grafts build or reuse the `node_modules` layer, worktrees run `npm ci`), then times each workload inside it. Values are medians over runs of each run's median sample, ± the spread ((max − min) / median). Workloads: ADR 0010.

## medium

| workload | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |
| build-cold | 773 ms ±2% | 1.91 s ±1% | 827 ms ±3% |
| rebuild | 243 ms ±0% | 315 ms ±17% ⚠ | 244 ms ±16% ⚠ |
| test | 153 ms ±6% | 194 ms ±11% ⚠ | 148 ms ±15% ⚠ |
| git-status | 70 ms (±33%) | 88 ms (±30%) | 44 ms (±15%) |
| git-diff | 34 ms (±63%) | 30 ms (±18%) | 23 ms (±6%) |
| git-commit | 60 ms (±72%) | 66 ms (±13%) | 47 ms (±11%) |
| rg | 52 ms (±3%) | 309 ms ±31% ⚠ | 53 ms (±13%) |
| find | 19 ms (±4%) | 118 ms ±14% ⚠ | 23 ms (±34%) |
| ls-R | 178 ms ±2% | 322 ms ±5% | 186 ms ±5% |
| write-10k-small | 252 ms ±15% ⚠ | 10.94 s ±12% ⚠ | 247 ms ±10% |
| write-1gib | 2.60 s ±2% | 3.06 s ±3% | 2.42 s ±5% |

## Reproducibility

12 of 20 values are within ±10% across 2 runs (others marked ⚠). Values below 100 ms, or from a single run, show the spread in parentheses and are not counted.
