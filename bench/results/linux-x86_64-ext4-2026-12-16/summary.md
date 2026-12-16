# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 1.97, 2.11, 2.02 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures small,rust,tree-10k,mixed --backends reflink,fuse --agents 1,4 --runs 2` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 498 ms ±3% | 547 ms ±14% ⚠ | 695 ms ±13% ⚠ | 695 ms ±13% ⚠ | 7.7 MiB ±0% | 7.7 MiB | 1252 | 1261 | 102.7 MiB | 12.7 MiB | 74 ms (±7%, below floor) |
| graft | 4 | 64 ms (±7%, below floor) | 536 ms ±13% ⚠ | 683 ms ±8% | 211 ms ±0% | 29.6 MiB ±0% | 7.4 MiB | 4687 | 4689 | 103.5 MiB | 12.8 MiB | 49 ms (±12%, below floor) |
| graft-fuse | 1 | 555 ms ±8% | 641 ms ±3% | 744 ms ±8% | 744 ms ±8% | 520.0 KiB (±0%, below floor) | 520.0 KiB | 114 | 1270 | 103.5 MiB | 12.6 MiB | 22 ms (±12%, below floor) |
| graft-fuse | 4 | 42 ms (±28%, below floor) | 616 ms ±8% | 741 ms ±6% | 221 ms ±12% ⚠ | 668.0 KiB (±0%, below floor) | 167.0 KiB | 132 | 4704 | 104.0 MiB | 12.5 MiB | 18 ms (±1%, below floor) |
| worktree | 1 | 108 ms ±8% | 122 ms ±5% | 647 ms ±2% | 647 ms ±2% | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.2 MiB | 4.4 MiB | 63 ms (±13%, below floor) |
| worktree | 4 | 117 ms ±4% | 140 ms ±8% | 672 ms ±12% ⚠ | 656 ms ±4% | 29.1 MiB ±0% | 7.3 MiB | 4549 | 4512 | 5.5 MiB | 4.4 MiB | 54 ms (±0%, below floor) |
| clone | 1 | 173 ms ±8% | 197 ms ±4% | 725 ms ±10% | 725 ms ±10% | 8.4 MiB ±0% | 8.4 MiB | 1418 | 2440 | n/a | n/a | 65 ms (±13%, below floor) |
| clone | 4 | 172 ms ±10% ⚠ | 217 ms ±10% ⚠ | 744 ms ±0% | 692 ms ±0% | 33.5 MiB ±0% | 8.4 MiB | 5672 | 9760 | n/a | n/a | 51 ms (±4%, below floor) |
| clone-shared | 1 | 141 ms ±11% ⚠ | 156 ms ±19% ⚠ | 692 ms ±4% | 692 ms ±4% | 7.4 MiB ±0% | 7.4 MiB | 1169 | 1169 | 5.4 MiB | n/a | 46 ms (±24%, below floor) |
| clone-shared | 4 | 136 ms ±5% | 155 ms ±3% | 678 ms ±8% | 679 ms ±1% | 29.6 MiB ±0% | 7.4 MiB | 4676 | 4676 | 5.4 MiB | n/a | 40 ms (±6%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 41 ms (±25%, below floor) | 51 ms (±11%, below floor) | 1.85 s ±3% | 1.85 s ±3% | 201.0 MiB ±0% | 201.0 MiB | 1419 | 1450 | 13.9 MiB | 12.5 MiB | 125 ms ±3% |
| graft | 4 | 44 ms (±42%, below floor) | 157 ms ±142% ⚠ | 1.97 s ±2% | 1.97 s ±2% | 804.1 MiB ±0% | 201.0 MiB | 5674 | 5778 | 13.8 MiB | 12.6 MiB | 96 ms (±11%, below floor) |
| graft-fuse | 1 | 44 ms (±3%, below floor) | 61 ms (±3%, below floor) | 3.86 s ±11% ⚠ | 3.86 s ±11% ⚠ | 203.2 MiB ±0% | 203.2 MiB | 884 | 2589 | 12.3 MiB | 12.7 MiB | 139 ms ±7% |
| graft-fuse | 4 | 46 ms (±4%, below floor) | 66 ms (±10%, below floor) | 3.80 s ±3% | 3.83 s ±1% | 802.8 MiB ±0% | 200.7 MiB | 3011 | 8910 | 12.6 MiB | 12.6 MiB | 147 ms ±10% |
| worktree | 1 | 59 ms (±29%, below floor) | 79 ms (±32%, below floor) | 1.88 s ±5% | 1.88 s ±5% | 200.9 MiB ±0% | 200.9 MiB | 1412 | 1428 | 5.5 MiB | 4.3 MiB | 142 ms ±17% ⚠ |
| worktree | 4 | 51 ms (±21%, below floor) | 68 ms (±0%, below floor) | 1.87 s ±9% | 1.89 s ±3% | 803.6 MiB ±0% | 200.9 MiB | 5645 | 5712 | 5.5 MiB | 4.4 MiB | 112 ms ±0% |
| clone | 1 | 72 ms (±21%, below floor) | 96 ms (±16%, below floor) | 1.96 s ±4% | 1.96 s ±4% | 201.7 MiB ±0% | 201.7 MiB | 1617 | 1943 | n/a | n/a | 106 ms ±9% |
| clone | 4 | 86 ms (±23%, below floor) | 110 ms ±5% | 1.93 s ±4% | 1.93 s ±3% | 806.8 MiB ±0% | 201.7 MiB | 6468 | 7772 | n/a | n/a | 92 ms (±8%, below floor) |
| clone-shared | 1 | 70 ms (±3%, below floor) | 89 ms (±10%, below floor) | 1.90 s ±5% | 1.90 s ±5% | 201.0 MiB ±0% | 201.0 MiB | 1443 | 1469 | 5.4 MiB | n/a | 100 ms ±2% |
| clone-shared | 4 | 60 ms (±34%, below floor) | 83 ms (±21%, below floor) | 1.90 s ±2% | 1.85 s ±3% | 804.1 MiB ±0% | 201.0 MiB | 5772 | 5876 | 5.5 MiB | n/a | 84 ms (±9%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 213 ms ±1% | 223 ms ±5% | 214 ms ±1% | 214 ms ±1% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 23.0 MiB | 12.7 MiB | 348 ms ±9% |
| graft | 4 | 186 ms ±9% | 222 ms ±4% | 218 ms ±2% | 184 ms ±7% | 320.9 MiB ±0% | 80.2 MiB | 40.5k | 40.5k | 23.0 MiB | 12.9 MiB | 318 ms ±1% |
| graft-fuse | 1 | 48 ms (±24%, below floor) | 54 ms (±6%, below floor) | 52 ms (±24%, below floor) | 52 ms (±24%, below floor) | 76.0 KiB (±0%, below floor) | 76.0 KiB | 7 | 10.1k | 12.9 MiB | 12.7 MiB | 43 ms (±15%, below floor) |
| graft-fuse | 4 | 42 ms (±11%, below floor) | 56 ms (±12%, below floor) | 52 ms (±27%, below floor) | 42 ms (±21%, below floor) | 192.0 KiB (±0%, below floor) | 48.0 KiB | 22 | 40.5k | 12.7 MiB | 12.8 MiB | 39 ms (±12%, below floor) |
| worktree | 1 | 758 ms ±5% | 825 ms ±4% | 759 ms ±5% | 759 ms ±5% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 46.4 MiB | 4.4 MiB | 352 ms ±3% |
| worktree | 4 | 735 ms ±3% | 794 ms ±2% | 772 ms ±1% | 731 ms ±3% | 320.8 MiB ±0% | 80.2 MiB | 40.5k | 40.4k | 46.4 MiB | 4.4 MiB | 350 ms ±7% |
| clone | 1 | 834 ms ±9% | 876 ms ±9% | 835 ms ±9% | 835 ms ±9% | 80.3 MiB ±0% | 80.3 MiB | 10.1k | 10.1k | n/a | n/a | 296 ms ±10% ⚠ |
| clone | 4 | 791 ms ±0% | 830 ms ±2% | 797 ms ±1% | 780 ms ±3% | 321.3 MiB ±0% | 80.3 MiB | 40.6k | 40.6k | n/a | n/a | 281 ms ±2% |
| clone-shared | 1 | 915 ms ±4% | 999 ms ±7% | 916 ms ±4% | 916 ms ±4% | 80.3 MiB ±0% | 80.3 MiB | 10.1k | 10.1k | 46.3 MiB | n/a | 298 ms ±8% |
| clone-shared | 4 | 911 ms ±4% | 955 ms ±3% | 932 ms ±5% | 897 ms ±5% | 321.3 MiB ±0% | 80.3 MiB | 40.6k | 40.6k | 46.3 MiB | n/a | 287 ms ±3% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 235 ms ±8% | 249 ms ±7% | 236 ms ±8% | 236 ms ±8% | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 23.0 MiB | 12.9 MiB | 345 ms ±6% |
| graft | 4 | 191 ms ±6% | 249 ms ±7% | 241 ms ±8% | 186 ms ±4% | 576.9 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 22.7 MiB | 13.0 MiB | 349 ms ±3% |
| graft-fuse | 1 | 51 ms (±20%, below floor) | 58 ms (±5%, below floor) | 54 ms (±15%, below floor) | 54 ms (±15%, below floor) | 76.0 KiB (±0%, below floor) | 76.0 KiB | 7 | 10.1k | 12.8 MiB | 12.8 MiB | 38 ms (±12%, below floor) |
| graft-fuse | 4 | 41 ms (±22%, below floor) | 55 ms (±1%, below floor) | 53 ms (±12%, below floor) | 44 ms (±15%, below floor) | 192.0 KiB (±0%, below floor) | 48.0 KiB | 22 | 40.5k | 12.9 MiB | 12.8 MiB | 43 ms (±26%, below floor) |
| worktree | 1 | 884 ms ±2% | 985 ms ±10% | 886 ms ±2% | 886 ms ±2% | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 117.9 MiB | 4.4 MiB | 392 ms ±2% |
| worktree | 4 | 860 ms ±3% | 936 ms ±4% | 885 ms ±9% | 848 ms ±0% | 576.8 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 117.9 MiB | 4.3 MiB | 384 ms ±6% |
| clone | 1 | 888 ms ±6% | 965 ms ±5% | 889 ms ±6% | 889 ms ±6% | 144.3 MiB ±0% | 144.3 MiB | 10.2k | 10.2k | n/a | n/a | 323 ms ±1% |
| clone | 4 | 893 ms ±1% | 937 ms ±2% | 919 ms ±1% | 886 ms ±1% | 577.3 MiB ±0% | 144.3 MiB | 40.6k | 40.6k | n/a | n/a | 300 ms ±0% |
| clone-shared | 1 | 1.00 s ±2% | 1.10 s ±12% ⚠ | 1.00 s ±2% | 1.00 s ±2% | 144.3 MiB ±0% | 144.3 MiB | 10.2k | 10.2k | 118.2 MiB | n/a | 309 ms ±4% |
| clone-shared | 4 | 975 ms ±1% | 1.04 s ±2% | 1.01 s ±4% | 972 ms ±0% | 577.3 MiB ±0% | 144.3 MiB | 40.6k | 40.6k | 118.0 MiB | n/a | 293 ms ±3% |

## Reproducibility

165 of 181 values are within ±10% across 2 runs (16 outside, marked ⚠). 59 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
