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
| load average at start | 1.07, 1.64, 2.00 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-15 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures small,rust,tree-10k,mixed,deep --backends reflink,fuse --agents 1,4 --runs 2 --methods graft,worktree,clone-shared` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 504 ms ±8% | 543 ms ±7% | 664 ms ±10% ⚠ | 664 ms ±10% ⚠ | 868.0 KiB (±0%, below floor) | 868.0 KiB | 1252 | 1260 | 103.2 MiB | 12.4 MiB | 66 ms (±9%, below floor) |
| graft | 4 | 83 ms (±18%, below floor) | 504 ms ±10% ⚠ | 636 ms ±6% | 241 ms ±11% ⚠ | 3.0 MiB ±1% | 778.0 KiB | 4687 | 4688 | 103.5 MiB | 12.4 MiB | 66 ms (±7%, below floor) |
| graft-fuse | 1 | 573 ms ±11% ⚠ | 656 ms ±18% ⚠ | 736 ms ±13% ⚠ | 736 ms ±13% ⚠ | 636.0 KiB (±5%, below floor) | 636.0 KiB | 114 | 1270 | 103.3 MiB | 12.4 MiB | 15 ms (±2%, below floor) |
| graft-fuse | 4 | 41 ms (±6%, below floor) | 620 ms ±9% | 807 ms ±15% ⚠ | 222 ms ±3% | 786.0 KiB (±0%, below floor) | 196.5 KiB | 132 | 4704 | 97.9 MiB | 12.4 MiB | 13 ms (±17%, below floor) |
| worktree | 1 | 126 ms ±2% | 140 ms ±15% ⚠ | 636 ms ±7% | 636 ms ±7% | 7.5 MiB ±0% | 7.5 MiB | 1138 | 1128 | 5.5 MiB | 4.4 MiB | 76 ms (±34%, below floor) |
| worktree | 4 | 114 ms ±5% | 129 ms ±4% | 592 ms ±8% | 623 ms ±11% ⚠ | 30.9 MiB ±0% | 7.7 MiB | 4549 | 4512 | 5.3 MiB | 4.4 MiB | 83 ms (±29%, below floor) |
| clone-shared | 1 | 145 ms ±6% | 170 ms ±20% ⚠ | 667 ms ±14% ⚠ | 667 ms ±14% ⚠ | 7.6 MiB ±0% | 7.6 MiB | 1169 | 1169 | 5.5 MiB | n/a | 54 ms (±2%, below floor) |
| clone-shared | 4 | 124 ms ±13% ⚠ | 152 ms ±5% | 667 ms ±9% | 630 ms ±2% | 31.3 MiB ±0% | 7.8 MiB | 4676 | 4676 | 5.5 MiB | n/a | 47 ms (±7%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 47 ms (±21%, below floor) | 57 ms (±2%, below floor) | 1.72 s ±3% | 1.72 s ±3% | 199.7 MiB ±0% | 199.7 MiB | 1419 | 1449 | 13.6 MiB | 12.4 MiB | 100 ms ±28% ⚠ |
| graft | 4 | 51 ms (±35%, below floor) | 422 ms ±74% ⚠ | 1.74 s ±3% | 1.83 s ±2% | 799.7 MiB ±0% | 199.9 MiB | 5674 | 5777 | 13.6 MiB | 12.5 MiB | 108 ms ±7% |
| graft-fuse | 1 | 38 ms (±44%, below floor) | 53 ms (±9%, below floor) | 3.77 s ±2% | 3.77 s ±2% | 203.5 MiB ±0% | 203.5 MiB | 885 | 2591 | 12.1 MiB | 12.4 MiB | 107 ms ±12% ⚠ |
| graft-fuse | 4 | 35 ms (±37%, below floor) | 52 ms (±7%, below floor) | 3.96 s ±4% | 4.09 s ±6% | 807.0 MiB ±0% | 201.7 MiB | 3012 | 8911 | 12.2 MiB | 12.3 MiB | 92 ms (±6%, below floor) |
| worktree | 1 | 42 ms (±40%, below floor) | 57 ms (±5%, below floor) | 1.74 s ±2% | 1.74 s ±2% | 200.6 MiB ±0% | 200.6 MiB | 1412 | 1428 | 5.3 MiB | 4.4 MiB | 109 ms ±27% ⚠ |
| worktree | 4 | 47 ms (±54%, below floor) | 62 ms (±9%, below floor) | 1.88 s ±1% | 1.81 s ±1% | 803.1 MiB ±0% | 200.8 MiB | 5645 | 5712 | 5.4 MiB | 4.4 MiB | 113 ms ±13% ⚠ |
| clone-shared | 1 | 61 ms (±0%, below floor) | 70 ms (±7%, below floor) | 1.70 s ±2% | 1.70 s ±2% | 200.7 MiB ±0% | 200.7 MiB | 1443 | 1469 | 5.3 MiB | n/a | 82 ms (±24%, below floor) |
| clone-shared | 4 | 50 ms (±8%, below floor) | 66 ms (±20%, below floor) | 1.81 s ±7% | 1.71 s ±4% | 803.5 MiB ±0% | 200.9 MiB | 5772 | 5876 | 5.3 MiB | n/a | 71 ms (±11%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 467 ms ±4% | 481 ms ±7% | 468 ms ±4% | 468 ms ±4% | 5.9 MiB ±0% | 5.9 MiB | 10.1k | 10.1k | 21.0 MiB | 12.6 MiB | 458 ms ±1% |
| graft | 4 | 468 ms ±11% ⚠ | 525 ms ±0% | 464 ms ±13% ⚠ | 476 ms ±9% | 24.6 MiB ±0% | 6.1 MiB | 40.5k | 40.5k | 21.1 MiB | 12.6 MiB | 444 ms ±5% |
| graft-fuse | 1 | 45 ms (±12%, below floor) | 54 ms (±10%, below floor) | 47 ms (±6%, below floor) | 47 ms (±6%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.1k | 12.5 MiB | 12.5 MiB | 35 ms (±18%, below floor) |
| graft-fuse | 4 | 39 ms (±5%, below floor) | 53 ms (±8%, below floor) | 46 ms (±2%, below floor) | 40 ms (±6%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.7 MiB | 12.7 MiB | 32 ms (±1%, below floor) |
| worktree | 1 | 776 ms ±1% | 799 ms ±2% | 777 ms ±1% | 777 ms ±1% | 84.9 MiB ±0% | 84.9 MiB | 10.1k | 10.1k | 46.3 MiB | 4.4 MiB | 553 ms ±0% |
| worktree | 4 | 748 ms ±3% | 787 ms ±1% | 734 ms ±3% | 748 ms ±3% | 340.2 MiB ±0% | 85.1 MiB | 40.5k | 40.4k | 46.4 MiB | 4.3 MiB | 528 ms ±1% |
| clone-shared | 1 | 824 ms ±5% | 862 ms ±4% | 825 ms ±5% | 825 ms ±5% | 85.0 MiB ±0% | 85.0 MiB | 10.1k | 10.1k | 46.2 MiB | n/a | 508 ms ±10% |
| clone-shared | 4 | 840 ms ±2% | 896 ms ±2% | 850 ms ±0% | 834 ms ±3% | 340.6 MiB ±0% | 85.2 MiB | 40.6k | 40.6k | 46.2 MiB | n/a | 486 ms ±8% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 466 ms ±1% | 491 ms ±1% | 467 ms ±1% | 467 ms ±1% | 5.9 MiB ±0% | 5.9 MiB | 10.1k | 10.1k | 21.1 MiB | 12.5 MiB | 454 ms ±8% |
| graft | 4 | 459 ms ±4% | 490 ms ±1% | 486 ms ±1% | 445 ms ±2% | 24.6 MiB ±0% | 6.1 MiB | 40.5k | 40.5k | 21.3 MiB | 12.6 MiB | 445 ms ±7% |
| graft-fuse | 1 | 43 ms (±19%, below floor) | 54 ms (±13%, below floor) | 47 ms (±24%, below floor) | 47 ms (±24%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.1k | 12.5 MiB | 12.8 MiB | 35 ms (±15%, below floor) |
| graft-fuse | 4 | 39 ms (±23%, below floor) | 52 ms (±19%, below floor) | 47 ms (±3%, below floor) | 35 ms (±6%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.5 MiB | 12.6 MiB | 33 ms (±15%, below floor) |
| worktree | 1 | 800 ms ±5% | 875 ms ±1% | 801 ms ±5% | 801 ms ±5% | 148.9 MiB ±0% | 148.9 MiB | 10.1k | 10.1k | 117.8 MiB | 4.3 MiB | 541 ms ±2% |
| worktree | 4 | 799 ms ±0% | 894 ms ±8% | 849 ms ±5% | 782 ms ±2% | 596.2 MiB ±0% | 149.1 MiB | 40.5k | 40.5k | 117.9 MiB | 4.3 MiB | 564 ms ±5% |
| clone-shared | 1 | 935 ms ±1% | 987 ms ±1% | 936 ms ±1% | 936 ms ±1% | 148.9 MiB ±0% | 148.9 MiB | 10.2k | 10.2k | 117.9 MiB | n/a | 495 ms ±6% |
| clone-shared | 4 | 891 ms ±5% | 1.02 s ±13% ⚠ | 910 ms ±11% ⚠ | 892 ms ±5% | 596.6 MiB ±0% | 149.2 MiB | 40.6k | 40.6k | 118.0 MiB | n/a | 508 ms ±1% |

## deep (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 588 ms ±1% | 651 ms ±8% | 590 ms ±1% | 590 ms ±1% | 7.5 MiB ±0% | 7.5 MiB | 10.2k | 10.2k | 31.7 MiB | 12.6 MiB | 455 ms ±3% |
| graft | 4 | 573 ms ±2% | 618 ms ±2% | 593 ms ±1% | 574 ms ±2% | 30.8 MiB ±0% | 7.7 MiB | 40.6k | 40.6k | 31.6 MiB | 12.7 MiB | 440 ms ±1% |
| graft-fuse | 1 | 47 ms (±11%, below floor) | 58 ms (±7%, below floor) | 48 ms (±11%, below floor) | 48 ms (±11%, below floor) | 60.0 KiB (±0%, below floor) | 60.0 KiB | 7 | 10.2k | 12.5 MiB | 12.7 MiB | 34 ms (±7%, below floor) |
| graft-fuse | 4 | 43 ms (±0%, below floor) | 63 ms (±28%, below floor) | 51 ms (±25%, below floor) | 46 ms (±12%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.7k | 12.5 MiB | 12.5 MiB | 34 ms (±11%, below floor) |
| worktree | 1 | 887 ms ±4% | 964 ms ±1% | 889 ms ±4% | 889 ms ±4% | 86.4 MiB ±0% | 86.4 MiB | 10.2k | 10.1k | 47.9 MiB | 4.4 MiB | 705 ms ±9% |
| worktree | 4 | 857 ms ±1% | 963 ms ±8% | 886 ms ±2% | 847 ms ±1% | 346.4 MiB ±0% | 86.6 MiB | 40.6k | 40.6k | 47.8 MiB | 4.3 MiB | 632 ms ±13% ⚠ |
| clone-shared | 1 | 983 ms ±7% | 1.03 s ±13% ⚠ | 985 ms ±7% | 985 ms ±7% | 86.5 MiB ±0% | 86.5 MiB | 10.2k | 10.2k | 47.6 MiB | n/a | 497 ms ±4% |
| clone-shared | 4 | 934 ms ±5% | 1.04 s ±10% | 965 ms ±4% | 920 ms ±3% | 346.8 MiB ±0% | 86.7 MiB | 40.7k | 40.7k | 47.8 MiB | n/a | 477 ms ±1% |

## Reproducibility

147 of 173 values are within ±10% across 2 runs (26 outside, marked ⚠). 67 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
