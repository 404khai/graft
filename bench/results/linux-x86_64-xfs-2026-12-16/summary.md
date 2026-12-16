# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 0.08, 1.01, 1.77 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc --backends reflink,fuse --agents 1,4 --fixtures small,rust,tree-10k,mixed,deep --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 525 ms ±8% | 593 ms ±12% ⚠ | 691 ms ±4% | 691 ms ±4% | 644.0 KiB (±0%, below floor) | 644.0 KiB | 1252 | 1260 | 102.8 MiB | 12.6 MiB | 70 ms (±21%, below floor) |
| graft | 4 | 76 ms (±31%, below floor) | 551 ms ±16% ⚠ | 699 ms ±19% ⚠ | 253 ms ±2% | 2.5 MiB ±1% | 648.0 KiB | 4687 | 4688 | 102.9 MiB | 12.7 MiB | 63 ms (±16%, below floor) |
| graft-fuse | 1 | 568 ms ±6% | 635 ms ±10% | 759 ms ±6% | 759 ms ±6% | 500.0 KiB (±6%, below floor) | 500.0 KiB | 114 | 1270 | 103.2 MiB | 12.7 MiB | 17 ms (±4%, below floor) |
| graft-fuse | 4 | 37 ms (±40%, below floor) | 554 ms ±7% | 743 ms ±7% | 214 ms ±11% ⚠ | 754.0 KiB (±4%, below floor) | 188.5 KiB | 132 | 4704 | 103.0 MiB | 12.8 MiB | 15 ms (±48%, below floor) |
| worktree | 1 | 118 ms ±19% ⚠ | 151 ms ±28% ⚠ | 679 ms ±14% ⚠ | 679 ms ±14% ⚠ | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.4 MiB | 4.4 MiB | 89 ms (±23%, below floor) |
| worktree | 4 | 120 ms ±12% ⚠ | 146 ms ±28% ⚠ | 671 ms ±7% | 658 ms ±5% | 30.4 MiB ±0% | 7.6 MiB | 4549 | 4512 | 5.5 MiB | 4.4 MiB | 84 ms (±30%, below floor) |
| clone | 1 | 161 ms ±12% ⚠ | 182 ms ±13% ⚠ | 698 ms ±15% ⚠ | 698 ms ±15% ⚠ | 7.5 MiB ±0% | 7.5 MiB | 1418 | 2440 | n/a | n/a | 63 ms (±18%, below floor) |
| clone | 4 | 156 ms ±4% | 174 ms ±10% | 720 ms ±4% | 717 ms ±10% ⚠ | 31.5 MiB ±0% | 7.9 MiB | 5672 | 9760 | n/a | n/a | 69 ms (±8%, below floor) |
| clone-shared | 1 | 127 ms ±5% | 157 ms ±18% ⚠ | 688 ms ±4% | 688 ms ±4% | 7.4 MiB ±0% | 7.4 MiB | 1169 | 1169 | 5.6 MiB | n/a | 55 ms (±22%, below floor) |
| clone-shared | 4 | 138 ms ±9% | 180 ms ±28% ⚠ | 673 ms ±4% | 661 ms ±8% | 30.8 MiB ±0% | 7.7 MiB | 4676 | 4676 | 5.5 MiB | n/a | 51 ms (±10%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 34 ms (±44%, below floor) | 48 ms (±14%, below floor) | 1.83 s ±1% | 1.83 s ±1% | 199.3 MiB ±0% | 199.3 MiB | 1418 | 1449 | 14.0 MiB | 12.7 MiB | 106 ms ±20% ⚠ |
| graft | 4 | 38 ms (±36%, below floor) | 167 ms ±69% ⚠ | 1.78 s ±14% ⚠ | 1.86 s ±7% | 799.1 MiB ±0% | 199.8 MiB | 5673 | 5777 | 13.7 MiB | 12.6 MiB | 114 ms ±11% ⚠ |
| graft-fuse | 1 | 39 ms (±41%, below floor) | 57 ms (±22%, below floor) | 3.33 s ±3% | 3.33 s ±3% | 200.9 MiB ±1% | 200.9 MiB | 883 | 2588 | 12.8 MiB | 12.7 MiB | 114 ms ±18% ⚠ |
| graft-fuse | 4 | 39 ms (±20%, below floor) | 58 ms (±12%, below floor) | 3.52 s ±5% | 3.35 s ±2% | 802.5 MiB ±0% | 200.6 MiB | 3010 | 8911 | 12.6 MiB | 12.7 MiB | 103 ms ±5% |
| worktree | 1 | 62 ms (±29%, below floor) | 64 ms (±7%, below floor) | 1.83 s ±3% | 1.83 s ±3% | 200.4 MiB ±0% | 200.4 MiB | 1412 | 1428 | 5.3 MiB | 4.3 MiB | 121 ms ±23% ⚠ |
| worktree | 4 | 46 ms (±24%, below floor) | 64 ms (±7%, below floor) | 1.80 s ±10% | 1.82 s ±4% | 802.5 MiB ±0% | 200.6 MiB | 5645 | 5712 | 5.5 MiB | 4.4 MiB | 121 ms ±17% ⚠ |
| clone | 1 | 71 ms (±51%, below floor) | 95 ms (±24%, below floor) | 1.87 s ±3% | 1.87 s ±3% | 200.4 MiB ±0% | 200.4 MiB | 1624 | 1974 | n/a | n/a | 85 ms (±39%, below floor) |
| clone | 4 | 86 ms (±5%, below floor) | 98 ms (±2%, below floor) | 1.90 s ±6% | 1.91 s ±8% | 803.3 MiB ±0% | 200.8 MiB | 6496 | 7896 | n/a | n/a | 112 ms ±19% ⚠ |
| clone-shared | 1 | 74 ms (±7%, below floor) | 81 ms (±10%, below floor) | 1.88 s ±2% | 1.88 s ±2% | 200.4 MiB ±0% | 200.4 MiB | 1443 | 1469 | 5.3 MiB | n/a | 104 ms ±19% ⚠ |
| clone-shared | 4 | 69 ms (±2%, below floor) | 79 ms (±6%, below floor) | 1.92 s ±4% | 1.88 s ±5% | 802.9 MiB ±0% | 200.7 MiB | 5772 | 5876 | 5.5 MiB | n/a | 94 ms (±4%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 286 ms ±4% | 298 ms ±2% | 287 ms ±4% | 287 ms ±4% | 5.4 MiB ±0% | 5.4 MiB | 10.1k | 10.1k | 18.6 MiB | 12.7 MiB | 474 ms ±8% |
| graft | 4 | 261 ms ±7% | 296 ms ±6% | 296 ms ±3% | 259 ms ±11% ⚠ | 24.0 MiB ±0% | 6.0 MiB | 40.5k | 40.5k | 18.7 MiB | 13.0 MiB | 462 ms ±6% |
| graft-fuse | 1 | 49 ms (±13%, below floor) | 52 ms (±49%, below floor) | 50 ms (±19%, below floor) | 50 ms (±19%, below floor) | 64.0 KiB (±0%, below floor) | 64.0 KiB | 7 | 10.1k | 13.3 MiB | 13.1 MiB | 40 ms (±15%, below floor) |
| graft-fuse | 4 | 45 ms (±15%, below floor) | 60 ms (±13%, below floor) | 51 ms (±19%, below floor) | 43 ms (±38%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.9 MiB | 13.0 MiB | 39 ms (±22%, below floor) |
| worktree | 1 | 750 ms ±4% | 825 ms ±2% | 751 ms ±4% | 751 ms ±4% | 84.3 MiB ±0% | 84.3 MiB | 10.1k | 10.1k | 46.3 MiB | 4.4 MiB | 550 ms ±17% ⚠ |
| worktree | 4 | 764 ms ±11% ⚠ | 827 ms ±17% ⚠ | 792 ms ±8% | 765 ms ±13% ⚠ | 339.7 MiB ±0% | 84.9 MiB | 40.5k | 40.4k | 46.3 MiB | 4.4 MiB | 546 ms ±9% |
| clone | 1 | 758 ms ±6% | 790 ms ±10% ⚠ | 759 ms ±6% | 759 ms ±6% | 84.4 MiB ±0% | 84.4 MiB | 10.2k | 10.2k | n/a | n/a | 516 ms ±6% |
| clone | 4 | 761 ms ±3% | 793 ms ±6% | 768 ms ±7% | 756 ms ±4% | 340.1 MiB ±0% | 85.0 MiB | 40.7k | 40.8k | n/a | n/a | 506 ms ±7% |
| clone-shared | 1 | 837 ms ±5% | 918 ms ±8% | 838 ms ±5% | 838 ms ±5% | 84.4 MiB ±0% | 84.4 MiB | 10.1k | 10.1k | 46.3 MiB | n/a | 483 ms ±12% ⚠ |
| clone-shared | 4 | 838 ms ±7% | 928 ms ±7% | 879 ms ±12% ⚠ | 842 ms ±5% | 340.1 MiB ±0% | 85.0 MiB | 40.6k | 40.6k | 46.2 MiB | n/a | 483 ms ±10% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 291 ms ±4% | 326 ms ±4% | 292 ms ±4% | 292 ms ±4% | 5.4 MiB ±0% | 5.4 MiB | 10.1k | 10.1k | 18.9 MiB | 12.9 MiB | 487 ms ±8% |
| graft | 4 | 266 ms ±1% | 299 ms ±6% | 296 ms ±4% | 262 ms ±1% | 24.0 MiB ±0% | 6.0 MiB | 40.5k | 40.5k | 18.9 MiB | 12.7 MiB | 445 ms ±4% |
| graft-fuse | 1 | 50 ms (±18%, below floor) | 59 ms (±23%, below floor) | 52 ms (±19%, below floor) | 52 ms (±19%, below floor) | 64.0 KiB (±0%, below floor) | 64.0 KiB | 7 | 10.1k | 13.1 MiB | 13.0 MiB | 49 ms (±28%, below floor) |
| graft-fuse | 4 | 41 ms (±21%, below floor) | 58 ms (±9%, below floor) | 57 ms (±20%, below floor) | 44 ms (±11%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.5k | 12.9 MiB | 13.0 MiB | 42 ms (±23%, below floor) |
| worktree | 1 | 842 ms ±5% | 899 ms ±17% ⚠ | 843 ms ±5% | 843 ms ±5% | 148.3 MiB ±0% | 148.3 MiB | 10.1k | 10.1k | 117.8 MiB | 4.4 MiB | 566 ms ±11% ⚠ |
| worktree | 4 | 814 ms ±4% | 873 ms ±4% | 829 ms ±2% | 815 ms ±5% | 595.7 MiB ±0% | 148.9 MiB | 40.5k | 40.5k | 118.0 MiB | 4.2 MiB | 553 ms ±12% ⚠ |
| clone | 1 | 826 ms ±2% | 875 ms ±6% | 827 ms ±2% | 827 ms ±2% | 148.4 MiB ±0% | 148.4 MiB | 10.2k | 10.2k | n/a | n/a | 517 ms ±2% |
| clone | 4 | 815 ms ±5% | 919 ms ±3% | 845 ms ±8% | 816 ms ±3% | 596.0 MiB ±0% | 149.0 MiB | 40.6k | 40.6k | n/a | n/a | 518 ms ±10% ⚠ |
| clone-shared | 1 | 948 ms ±7% | 992 ms ±8% | 949 ms ±7% | 949 ms ±7% | 148.4 MiB ±0% | 148.4 MiB | 10.2k | 10.2k | 118.1 MiB | n/a | 514 ms ±8% |
| clone-shared | 4 | 901 ms ±4% | 975 ms ±11% ⚠ | 941 ms ±5% | 902 ms ±5% | 596.1 MiB ±0% | 149.0 MiB | 40.6k | 40.6k | 118.0 MiB | n/a | 512 ms ±3% |

## deep (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 356 ms ±2% | 382 ms ±5% | 357 ms ±2% | 357 ms ±2% | 6.9 MiB ±0% | 6.9 MiB | 10.2k | 10.2k | 23.9 MiB | 12.9 MiB | 473 ms ±2% |
| graft | 4 | 327 ms ±3% | 369 ms ±4% | 364 ms ±1% | 324 ms ±2% | 30.2 MiB ±0% | 7.6 MiB | 40.6k | 40.6k | 23.9 MiB | 12.6 MiB | 466 ms ±8% |
| graft-fuse | 1 | 48 ms (±28%, below floor) | 61 ms (±10%, below floor) | 53 ms (±24%, below floor) | 53 ms (±24%, below floor) | 64.0 KiB (±0%, below floor) | 64.0 KiB | 7 | 10.2k | 13.2 MiB | 13.2 MiB | 57 ms (±17%, below floor) |
| graft-fuse | 4 | 48 ms (±39%, below floor) | 64 ms (±39%, below floor) | 61 ms (±24%, below floor) | 45 ms (±42%, below floor) | 178.0 KiB (±0%, below floor) | 44.5 KiB | 22 | 40.7k | 12.8 MiB | 13.2 MiB | 48 ms (±11%, below floor) |
| worktree | 1 | 883 ms ±2% | 953 ms ±22% ⚠ | 884 ms ±2% | 884 ms ±2% | 85.9 MiB ±0% | 85.9 MiB | 10.2k | 10.1k | 47.8 MiB | 4.4 MiB | 727 ms ±5% |
| worktree | 4 | 860 ms ±6% | 934 ms ±12% ⚠ | 894 ms ±5% | 874 ms ±8% | 345.8 MiB ±0% | 86.5 MiB | 40.6k | 40.6k | 48.0 MiB | 4.3 MiB | 644 ms ±6% |
| clone | 1 | 890 ms ±7% | 960 ms ±8% | 892 ms ±7% | 892 ms ±7% | 86.0 MiB ±0% | 86.0 MiB | 10.2k | 10.2k | n/a | n/a | 473 ms ±10% |
| clone | 4 | 865 ms ±5% | 934 ms ±6% | 876 ms ±6% | 864 ms ±7% | 346.2 MiB ±0% | 86.6 MiB | 40.7k | 40.8k | n/a | n/a | 504 ms ±3% |
| clone-shared | 1 | 1.04 s ±4% | 1.15 s ±9% | 1.04 s ±4% | 1.04 s ±4% | 86.0 MiB ±0% | 86.0 MiB | 10.2k | 10.2k | 47.8 MiB | n/a | 466 ms ±13% ⚠ |
| clone-shared | 4 | 1.01 s ±4% | 1.09 s ±15% ⚠ | 1.01 s ±8% | 1.01 s ±4% | 346.3 MiB ±0% | 86.6 MiB | 40.7k | 40.7k | 47.8 MiB | n/a | 489 ms ±4% |

## Reproducibility

185 of 228 values are within ±10% across 3 runs (43 outside, marked ⚠). 72 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
