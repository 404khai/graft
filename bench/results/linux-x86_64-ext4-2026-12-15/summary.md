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
| load average at start | 4.03, 3.86, 3.06 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-15 --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures small,rust,tree-10k,mixed --backends reflink,fuse --agents 1,4 --runs 2 --methods graft,worktree,clone-shared` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 532 ms ±12% ⚠ | 577 ms ±16% ⚠ | 692 ms ±9% | 692 ms ±9% | 7.7 MiB ±0% | 7.7 MiB | 1252 | 1261 | 104.6 MiB | 12.5 MiB | 61 ms (±51%, below floor) |
| graft | 4 | 64 ms (±11%, below floor) | 545 ms ±5% | 696 ms ±1% | 214 ms ±7% | 29.6 MiB ±0% | 7.4 MiB | 4687 | 4689 | 103.6 MiB | 12.4 MiB | 53 ms (±21%, below floor) |
| graft-fuse | 1 | 577 ms ±10% ⚠ | 625 ms ±13% ⚠ | 762 ms ±10% | 762 ms ±10% | 520.0 KiB (±0%, below floor) | 520.0 KiB | 114 | 1270 | 103.4 MiB | 12.4 MiB | 17 ms (±18%, below floor) |
| graft-fuse | 4 | 40 ms (±12%, below floor) | 637 ms ±4% | 778 ms ±2% | 228 ms ±10% ⚠ | 668.0 KiB (±0%, below floor) | 167.0 KiB | 132 | 4704 | 102.6 MiB | 12.4 MiB | 12 ms (±26%, below floor) |
| worktree | 1 | 130 ms ±5% | 154 ms ±5% | 673 ms ±4% | 673 ms ±4% | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.4 MiB | 4.3 MiB | 85 ms (±3%, below floor) |
| worktree | 4 | 112 ms ±26% ⚠ | 151 ms ±7% | 690 ms ±13% ⚠ | 655 ms ±12% ⚠ | 29.1 MiB ±0% | 7.3 MiB | 4549 | 4512 | 5.5 MiB | 4.3 MiB | 52 ms (±15%, below floor) |
| clone-shared | 1 | 132 ms ±20% ⚠ | 163 ms ±19% ⚠ | 670 ms ±12% ⚠ | 670 ms ±12% ⚠ | 7.4 MiB ±0% | 7.4 MiB | 1169 | 1169 | 5.4 MiB | n/a | 59 ms (±3%, below floor) |
| clone-shared | 4 | 134 ms ±3% | 188 ms ±1% | 696 ms ±4% | 624 ms ±1% | 29.6 MiB ±0% | 7.4 MiB | 4676 | 4676 | 5.5 MiB | n/a | 33 ms (±2%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 43 ms (±5%, below floor) | 52 ms (±21%, below floor) | 1.76 s ±6% | 1.76 s ±6% | 201.0 MiB ±0% | 201.0 MiB | 1419 | 1450 | 13.5 MiB | 12.3 MiB | 110 ms ±25% ⚠ |
| graft | 4 | 55 ms (±4%, below floor) | 301 ms ±31% ⚠ | 1.81 s ±5% | 1.84 s ±3% | 804.1 MiB ±0% | 201.0 MiB | 5674 | 5778 | 13.7 MiB | 12.3 MiB | 107 ms ±26% ⚠ |
| graft-fuse | 1 | 40 ms (±31%, below floor) | 62 ms (±13%, below floor) | 3.62 s ±2% | 3.62 s ±2% | 203.4 MiB ±0% | 203.4 MiB | 886 | 2587 | 12.2 MiB | 12.4 MiB | 134 ms ±17% ⚠ |
| graft-fuse | 4 | 41 ms (±0%, below floor) | 66 ms (±1%, below floor) | 3.49 s ±2% | 3.63 s ±4% | 806.7 MiB ±1% | 201.7 MiB | 3012 | 8911 | 12.3 MiB | 12.3 MiB | 129 ms ±15% ⚠ |
| worktree | 1 | 54 ms (±10%, below floor) | 65 ms (±11%, below floor) | 1.79 s ±5% | 1.79 s ±5% | 200.9 MiB ±0% | 200.9 MiB | 1412 | 1428 | 5.4 MiB | 4.3 MiB | 135 ms ±3% |
| worktree | 4 | 43 ms (±37%, below floor) | 67 ms (±1%, below floor) | 1.84 s ±0% | 1.75 s ±0% | 803.6 MiB ±0% | 200.9 MiB | 5645 | 5712 | 5.4 MiB | 4.3 MiB | 125 ms ±2% |
| clone-shared | 1 | 66 ms (±21%, below floor) | 76 ms (±6%, below floor) | 1.76 s ±0% | 1.76 s ±0% | 201.0 MiB ±0% | 201.0 MiB | 1443 | 1469 | 5.3 MiB | n/a | 94 ms (±7%, below floor) |
| clone-shared | 4 | 62 ms (±26%, below floor) | 73 ms (±11%, below floor) | 1.76 s ±13% ⚠ | 1.78 s ±2% | 804.1 MiB ±0% | 201.0 MiB | 5772 | 5876 | 5.4 MiB | n/a | 81 ms (±0%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 294 ms ±2% | 319 ms ±1% | 295 ms ±1% | 295 ms ±1% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 21.1 MiB | 12.6 MiB | 346 ms ±4% |
| graft | 4 | 258 ms ±0% | 307 ms ±7% | 301 ms ±4% | 254 ms ±1% | 320.9 MiB ±0% | 80.2 MiB | 40.5k | 40.5k | 21.0 MiB | 12.8 MiB | 316 ms ±11% ⚠ |
| graft-fuse | 1 | 40 ms (±25%, below floor) | 55 ms (±9%, below floor) | 42 ms (±25%, below floor) | 42 ms (±25%, below floor) | 76.0 KiB (±0%, below floor) | 76.0 KiB | 7 | 10.1k | 12.3 MiB | 12.7 MiB | 34 ms (±13%, below floor) |
| graft-fuse | 4 | 41 ms (±18%, below floor) | 60 ms (±0%, below floor) | 48 ms (±18%, below floor) | 41 ms (±25%, below floor) | 192.0 KiB (±0%, below floor) | 48.0 KiB | 22 | 40.5k | 12.2 MiB | 12.6 MiB | 35 ms (±7%, below floor) |
| worktree | 1 | 772 ms ±2% | 807 ms ±2% | 774 ms ±2% | 774 ms ±2% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 46.3 MiB | 4.3 MiB | 364 ms ±3% |
| worktree | 4 | 762 ms ±9% | 842 ms ±7% | 756 ms ±11% ⚠ | 772 ms ±10% | 320.8 MiB ±0% | 80.2 MiB | 40.5k | 40.4k | 46.2 MiB | 4.4 MiB | 347 ms ±5% |
| clone-shared | 1 | 876 ms ±3% | 918 ms ±0% | 877 ms ±3% | 877 ms ±3% | 80.3 MiB ±0% | 80.3 MiB | 10.1k | 10.1k | 46.1 MiB | n/a | 293 ms ±0% |
| clone-shared | 4 | 857 ms ±1% | 892 ms ±4% | 864 ms ±7% | 854 ms ±1% | 321.3 MiB ±0% | 80.3 MiB | 40.6k | 40.6k | 46.3 MiB | n/a | 281 ms ±2% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 301 ms ±5% | 324 ms ±2% | 302 ms ±5% | 302 ms ±5% | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 21.1 MiB | 12.5 MiB | 348 ms ±0% |
| graft | 4 | 297 ms ±10% | 642 ms ±11% ⚠ | 305 ms ±5% | 290 ms ±11% ⚠ | 576.9 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 21.1 MiB | 12.4 MiB | 326 ms ±5% |
| graft-fuse | 1 | 48 ms (±25%, below floor) | 63 ms (±4%, below floor) | 51 ms (±23%, below floor) | 51 ms (±23%, below floor) | 76.0 KiB (±0%, below floor) | 76.0 KiB | 7 | 10.1k | 12.6 MiB | 12.5 MiB | 36 ms (±15%, below floor) |
| graft-fuse | 4 | 46 ms (±22%, below floor) | 59 ms (±6%, below floor) | 54 ms (±21%, below floor) | 47 ms (±24%, below floor) | 192.0 KiB (±0%, below floor) | 48.0 KiB | 22 | 40.5k | 12.6 MiB | 12.5 MiB | 35 ms (±2%, below floor) |
| worktree | 1 | 861 ms ±5% | 925 ms ±7% | 862 ms ±5% | 862 ms ±5% | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 117.8 MiB | 4.3 MiB | 363 ms ±3% |
| worktree | 4 | 861 ms ±1% | 1.01 s ±9% | 885 ms ±9% | 853 ms ±2% | 576.8 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 117.7 MiB | 4.3 MiB | 359 ms ±3% |
| clone-shared | 1 | 938 ms ±1% | 985 ms ±5% | 939 ms ±1% | 939 ms ±1% | 144.3 MiB ±0% | 144.3 MiB | 10.2k | 10.2k | 117.9 MiB | n/a | 302 ms ±0% |
| clone-shared | 4 | 968 ms ±2% | 1.05 s ±2% | 989 ms ±5% | 951 ms ±3% | 577.3 MiB ±0% | 144.3 MiB | 40.6k | 40.6k | 118.1 MiB | n/a | 288 ms ±0% |

## Reproducibility

117 of 139 values are within ±10% across 2 runs (22 outside, marked ⚠). 53 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
