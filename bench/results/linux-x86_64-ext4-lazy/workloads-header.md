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
