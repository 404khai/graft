# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 1.21, 1.54, 1.58 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures small,rust,tree-10k,mixed,deep --backends reflink,fuse --agents 1,4 --runs 2` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 527 ms ±8% | 545 ms ±6% | 706 ms ±6% | 706 ms ±6% | 612.0 KiB (±0%, below floor) | 612.0 KiB | 1252 | 1260 | 101.2 MiB | 12.4 MiB | 72 ms (±20%, below floor) |
| graft | 4 | 69 ms (±21%, below floor) | 515 ms ±3% | 689 ms ±6% | 236 ms ±5% | 2.6 MiB ±0% | 672.0 KiB | 4687 | 4688 | 104.7 MiB | 12.6 MiB | 59 ms (±23%, below floor) |
| graft-fuse | 1 | 545 ms ±2% | 606 ms ±5% | 719 ms ±3% | 719 ms ±3% | 540.0 KiB (±6%, below floor) | 540.0 KiB | 114 | 1270 | 104.8 MiB | 12.4 MiB | 19 ms (±16%, below floor) |
| graft-fuse | 4 | 38 ms (±11%, below floor) | 617 ms ±4% | 762 ms ±2% | 209 ms ±3% | 594.0 KiB (±0%, below floor) | 148.5 KiB | 132 | 4704 | 104.3 MiB | 12.8 MiB | 15 ms (±18%, below floor) |
| worktree | 1 | 109 ms ±0% | 120 ms ±2% | 673 ms ±4% | 673 ms ±4% | 7.2 MiB ±0% | 7.2 MiB | 1138 | 1128 | 5.5 MiB | 4.3 MiB | 68 ms (±8%, below floor) |
| worktree | 4 | 115 ms ±3% | 136 ms ±22% ⚠ | 695 ms ±2% | 674 ms ±1% | 30.4 MiB ±0% | 7.6 MiB | 4549 | 4512 | 5.4 MiB | 4.3 MiB | 72 ms (±0%, below floor) |
| clone | 1 | 173 ms ±24% ⚠ | 207 ms ±13% ⚠ | 714 ms ±2% | 714 ms ±2% | 7.4 MiB ±0% | 7.4 MiB | 1418 | 2440 | n/a | n/a | 70 ms (±24%, below floor) |
| clone | 4 | 174 ms ±24% ⚠ | 194 ms ±36% ⚠ | 736 ms ±2% | 716 ms ±5% | 31.5 MiB ±0% | 7.9 MiB | 5672 | 9760 | n/a | n/a | 66 ms (±14%, below floor) |
| clone-shared | 1 | 134 ms ±3% | 153 ms ±10% ⚠ | 679 ms ±1% | 679 ms ±1% | 7.3 MiB ±0% | 7.3 MiB | 1169 | 1169 | 5.5 MiB | n/a | 43 ms (±3%, below floor) |
| clone-shared | 4 | 129 ms ±8% | 145 ms ±9% | 662 ms ±1% | 656 ms ±3% | 30.9 MiB ±0% | 7.7 MiB | 4676 | 4676 | 5.5 MiB | n/a | 46 ms (±4%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 36 ms (±15%, below floor) | 50 ms (±9%, below floor) | 1.86 s ±8% | 1.86 s ±8% | 199.4 MiB ±0% | 199.4 MiB | 1419 | 1449 | 13.9 MiB | 12.6 MiB | 95 ms (±10%, below floor) |
| graft | 4 | 38 ms (±14%, below floor) | 161 ms ±125% ⚠ | 1.85 s ±8% | 1.83 s ±1% | 799.2 MiB ±0% | 199.8 MiB | 5674 | 5777 | 14.1 MiB | 12.6 MiB | 91 ms (±22%, below floor) |
| graft-fuse | 1 | 43 ms (±2%, below floor) | 53 ms (±14%, below floor) | 4.08 s ±4% | 4.08 s ±4% | 203.6 MiB ±0% | 203.6 MiB | 886 | 2587 | 12.4 MiB | 12.5 MiB | 101 ms ±7% |
| graft-fuse | 4 | 38 ms (±15%, below floor) | 59 ms (±27%, below floor) | 4.03 s ±8% | 4.02 s ±2% | 805.4 MiB ±0% | 201.4 MiB | 3011 | 8910 | 12.5 MiB | 12.9 MiB | 106 ms ±7% |
| worktree | 1 | 39 ms (±10%, below floor) | 58 ms (±30%, below floor) | 1.91 s ±3% | 1.91 s ±3% | 200.3 MiB ±0% | 200.3 MiB | 1412 | 1428 | 5.4 MiB | 4.3 MiB | 96 ms (±6%, below floor) |
| worktree | 4 | 41 ms (±5%, below floor) | 63 ms (±2%, below floor) | 1.88 s ±2% | 1.91 s ±1% | 802.6 MiB ±0% | 200.7 MiB | 5645 | 5712 | 5.4 MiB | 4.3 MiB | 109 ms ±13% ⚠ |
| clone | 1 | 62 ms (±38%, below floor) | 77 ms (±31%, below floor) | 1.92 s ±6% | 1.92 s ±6% | 200.4 MiB ±0% | 200.4 MiB | 1617 | 1943 | n/a | n/a | 88 ms (±2%, below floor) |
| clone | 4 | 62 ms (±22%, below floor) | 83 ms (±13%, below floor) | 1.84 s ±4% | 1.82 s ±1% | 803.4 MiB ±0% | 200.8 MiB | 6468 | 7772 | n/a | n/a | 82 ms (±6%, below floor) |
| clone-shared | 1 | 47 ms (±7%, below floor) | 73 ms (±3%, below floor) | 1.85 s ±1% | 1.85 s ±1% | 200.4 MiB ±0% | 200.4 MiB | 1443 | 1469 | 5.4 MiB | n/a | 76 ms (±2%, below floor) |
| clone-shared | 4 | 46 ms (±10%, below floor) | 66 ms (±14%, below floor) | 1.89 s ±0% | 1.87 s ±5% | 803.0 MiB ±0% | 200.8 MiB | 5772 | 5876 | 5.3 MiB | n/a | 78 ms (±2%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 297 ms ±4% | 317 ms ±7% | 298 ms ±5% | 298 ms ±5% | 5.5 MiB ±0% | 5.5 MiB | 10.1k | 10.1k | 23.0 MiB | 13.0 MiB | 447 ms ±6% |
| graft | 4 | 280 ms ±2% | 349 ms ±16% ⚠ | 320 ms ±6% | 277 ms ±3% | 24.1 MiB ±0% | 6.0 MiB | 40.5k | 40.5k | 23.0 MiB | 12.7 MiB | 443 ms ±1% |
| graft-fuse | 1 | 36 ms (±6%, below floor) | 55 ms (±25%, below floor) | 40 ms (±0%, below floor) | 40 ms (±0%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.1k | 12.8 MiB | 13.1 MiB | 40 ms (±7%, below floor) |
| graft-fuse | 4 | 36 ms (±5%, below floor) | 54 ms (±23%, below floor) | 47 ms (±8%, below floor) | 37 ms (±11%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.8 MiB | 12.8 MiB | 38 ms (±3%, below floor) |
| worktree | 1 | 781 ms ±0% | 839 ms ±3% | 783 ms ±0% | 783 ms ±0% | 84.4 MiB ±0% | 84.4 MiB | 10.1k | 10.1k | 46.4 MiB | 4.4 MiB | 517 ms ±3% |
| worktree | 4 | 761 ms ±2% | 838 ms ±1% | 802 ms ±2% | 760 ms ±3% | 339.8 MiB ±0% | 84.9 MiB | 40.5k | 40.4k | 46.4 MiB | 4.4 MiB | 547 ms ±5% |
| clone | 1 | 761 ms ±1% | 851 ms ±9% | 762 ms ±1% | 762 ms ±1% | 84.5 MiB ±0% | 84.5 MiB | 10.1k | 10.1k | n/a | n/a | 460 ms ±7% |
| clone | 4 | 767 ms ±0% | 828 ms ±4% | 781 ms ±4% | 757 ms ±3% | 340.2 MiB ±0% | 85.0 MiB | 40.6k | 40.6k | n/a | n/a | 490 ms ±2% |
| clone-shared | 1 | 900 ms ±1% | 1.05 s ±14% ⚠ | 901 ms ±2% | 901 ms ±2% | 84.5 MiB ±0% | 84.5 MiB | 10.1k | 10.1k | 46.4 MiB | n/a | 455 ms ±0% |
| clone-shared | 4 | 880 ms ±13% ⚠ | 964 ms ±17% ⚠ | 931 ms ±12% ⚠ | 875 ms ±12% ⚠ | 340.2 MiB ±0% | 85.0 MiB | 40.6k | 40.6k | 46.4 MiB | n/a | 502 ms ±3% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 297 ms ±1% | 327 ms ±6% | 298 ms ±1% | 298 ms ±1% | 5.5 MiB ±0% | 5.5 MiB | 10.1k | 10.1k | 23.2 MiB | 12.7 MiB | 430 ms ±0% |
| graft | 4 | 287 ms ±7% | 317 ms ±10% | 302 ms ±6% | 287 ms ±9% | 24.2 MiB ±0% | 6.0 MiB | 40.5k | 40.5k | 23.2 MiB | 12.9 MiB | 442 ms ±9% |
| graft-fuse | 1 | 46 ms (±18%, below floor) | 53 ms (±7%, below floor) | 48 ms (±16%, below floor) | 48 ms (±16%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.1k | 12.7 MiB | 13.0 MiB | 45 ms (±16%, below floor) |
| graft-fuse | 4 | 41 ms (±27%, below floor) | 52 ms (±30%, below floor) | 48 ms (±30%, below floor) | 44 ms (±21%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.8 MiB | 12.8 MiB | 44 ms (±11%, below floor) |
| worktree | 1 | 887 ms ±9% | 924 ms ±11% ⚠ | 888 ms ±9% | 888 ms ±9% | 148.4 MiB ±0% | 148.4 MiB | 10.1k | 10.1k | 118.0 MiB | 4.4 MiB | 554 ms ±6% |
| worktree | 4 | 833 ms ±4% | 897 ms ±9% | 847 ms ±8% | 834 ms ±4% | 595.8 MiB ±0% | 148.9 MiB | 40.5k | 40.5k | 118.0 MiB | 4.3 MiB | 568 ms ±2% |
| clone | 1 | 816 ms ±1% | 933 ms ±0% | 816 ms ±1% | 816 ms ±1% | 148.5 MiB ±0% | 148.5 MiB | 10.2k | 10.2k | n/a | n/a | 490 ms ±1% |
| clone | 4 | 829 ms ±8% | 917 ms ±16% ⚠ | 864 ms ±17% ⚠ | 834 ms ±6% | 596.2 MiB ±0% | 149.0 MiB | 40.6k | 40.6k | n/a | n/a | 490 ms ±9% |
| clone-shared | 1 | 992 ms ±3% | 1.06 s ±5% | 993 ms ±3% | 993 ms ±3% | 148.5 MiB ±0% | 148.5 MiB | 10.2k | 10.2k | 118.1 MiB | n/a | 485 ms ±5% |
| clone-shared | 4 | 977 ms ±3% | 1.07 s ±16% ⚠ | 978 ms ±3% | 972 ms ±1% | 596.2 MiB ±0% | 149.0 MiB | 40.6k | 40.6k | 118.2 MiB | n/a | 498 ms ±9% |

## deep (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 381 ms ±2% | 398 ms ±0% | 382 ms ±2% | 382 ms ±2% | 7.0 MiB ±0% | 7.0 MiB | 10.2k | 10.2k | 33.8 MiB | 12.8 MiB | 432 ms ±4% |
| graft | 4 | 388 ms ±10% ⚠ | 405 ms ±10% | 377 ms ±8% | 392 ms ±10% | 30.3 MiB ±0% | 7.6 MiB | 40.6k | 40.6k | 33.6 MiB | 12.6 MiB | 461 ms ±2% |
| graft-fuse | 1 | 41 ms (±20%, below floor) | 57 ms (±10%, below floor) | 44 ms (±13%, below floor) | 44 ms (±13%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.2k | 12.9 MiB | 13.1 MiB | 42 ms (±17%, below floor) |
| graft-fuse | 4 | 40 ms (±28%, below floor) | 55 ms (±21%, below floor) | 50 ms (±6%, below floor) | 42 ms (±23%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.7k | 12.7 MiB | 13.1 MiB | 44 ms (±13%, below floor) |
| worktree | 1 | 894 ms ±1% | 930 ms ±5% | 895 ms ±1% | 895 ms ±1% | 85.9 MiB ±0% | 85.9 MiB | 10.2k | 10.1k | 47.9 MiB | 4.4 MiB | 699 ms ±16% ⚠ |
| worktree | 4 | 871 ms ±5% | 942 ms ±14% ⚠ | 861 ms ±2% | 874 ms ±6% | 346.0 MiB ±0% | 86.5 MiB | 40.6k | 40.6k | 47.9 MiB | 4.5 MiB | 645 ms ±7% |
| clone | 1 | 905 ms ±4% | 953 ms ±7% | 907 ms ±4% | 907 ms ±4% | 86.0 MiB ±0% | 86.0 MiB | 10.2k | 10.2k | n/a | n/a | 476 ms ±23% ⚠ |
| clone | 4 | 872 ms ±3% | 951 ms ±5% | 880 ms ±7% | 884 ms ±1% | 346.3 MiB ±0% | 86.6 MiB | 40.7k | 40.8k | n/a | n/a | 485 ms ±3% |
| clone-shared | 1 | 1.03 s ±6% | 1.08 s ±13% ⚠ | 1.03 s ±6% | 1.03 s ±6% | 86.0 MiB ±0% | 86.0 MiB | 10.2k | 10.2k | 47.9 MiB | n/a | 460 ms ±0% |
| clone-shared | 4 | 996 ms ±14% ⚠ | 1.03 s ±12% ⚠ | 1.01 s ±11% ⚠ | 998 ms ±15% ⚠ | 346.3 MiB ±0% | 86.6 MiB | 40.7k | 40.7k | 47.8 MiB | n/a | 479 ms ±0% |

## Reproducibility

196 of 223 values are within ±10% across 2 runs (27 outside, marked ⚠). 77 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
