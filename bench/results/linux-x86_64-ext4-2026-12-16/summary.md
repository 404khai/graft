# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 2.09, 2.66, 2.43 |
| command | `/workspace/graft/target/release/graft-bench run --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc --backends reflink,fuse --agents 1,4 --fixtures small,rust,tree-10k,mixed --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).

## small (1008 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 530 ms ±9% | 568 ms ±23% ⚠ | 706 ms ±14% ⚠ | 706 ms ±14% ⚠ | 7.7 MiB ±0% | 7.7 MiB | 1252 | 1261 | 105.0 MiB | 12.7 MiB | 75 ms (±36%, below floor) |
| graft | 4 | 55 ms (±39%, below floor) | 578 ms ±24% ⚠ | 740 ms ±18% ⚠ | 235 ms ±17% ⚠ | 29.6 MiB ±0% | 7.4 MiB | 4687 | 4689 | 102.7 MiB | 12.6 MiB | 45 ms (±13%, below floor) |
| graft-fuse | 1 | 576 ms ±7% | 624 ms ±10% | 752 ms ±4% | 752 ms ±4% | 524.0 KiB (±0%, below floor) | 524.0 KiB | 114 | 1270 | 103.1 MiB | 12.9 MiB | 24 ms (±26%, below floor) |
| graft-fuse | 4 | 47 ms (±3%, below floor) | 603 ms ±6% | 795 ms ±7% | 238 ms ±13% ⚠ | 684.0 KiB (±0%, below floor) | 171.0 KiB | 132 | 4704 | 103.0 MiB | 12.9 MiB | 21 ms (±21%, below floor) |
| worktree | 1 | 132 ms ±24% ⚠ | 162 ms ±23% ⚠ | 716 ms ±8% | 716 ms ±8% | 7.3 MiB ±0% | 7.3 MiB | 1138 | 1128 | 5.6 MiB | 4.3 MiB | 85 ms (±32%, below floor) |
| worktree | 4 | 140 ms ±15% ⚠ | 162 ms ±13% ⚠ | 706 ms ±7% | 712 ms ±11% ⚠ | 29.1 MiB ±0% | 7.3 MiB | 4549 | 4512 | 5.4 MiB | 4.4 MiB | 60 ms (±17%, below floor) |
| clone | 1 | 189 ms ±17% ⚠ | 233 ms ±15% ⚠ | 789 ms ±14% ⚠ | 789 ms ±14% ⚠ | 8.4 MiB ±0% | 8.4 MiB | 1418 | 2440 | n/a | n/a | 71 ms (±16%, below floor) |
| clone | 4 | 177 ms ±13% ⚠ | 232 ms ±2% | 750 ms ±12% ⚠ | 743 ms ±16% ⚠ | 33.5 MiB ±0% | 8.4 MiB | 5672 | 9760 | n/a | n/a | 49 ms (±3%, below floor) |
| clone-shared | 1 | 149 ms ±17% ⚠ | 183 ms ±12% ⚠ | 688 ms ±7% | 688 ms ±7% | 7.4 MiB ±0% | 7.4 MiB | 1169 | 1169 | 5.5 MiB | n/a | 58 ms (±36%, below floor) |
| clone-shared | 4 | 138 ms ±33% ⚠ | 155 ms ±24% ⚠ | 709 ms ±12% ⚠ | 675 ms ±20% ⚠ | 29.6 MiB ±0% | 7.4 MiB | 4676 | 4676 | 5.4 MiB | n/a | 34 ms (±5%, below floor) |

## rust (244 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 45 ms (±23%, below floor) | 49 ms (±18%, below floor) | 1.87 s ±10% ⚠ | 1.87 s ±10% ⚠ | 201.0 MiB ±0% | 201.0 MiB | 1419 | 1450 | 13.9 MiB | 12.7 MiB | 124 ms ±5% |
| graft | 4 | 41 ms (±50%, below floor) | 315 ms ±89% ⚠ | 1.89 s ±7% | 1.88 s ±10% | 804.1 MiB ±0% | 201.0 MiB | 5674 | 5778 | 13.9 MiB | 12.7 MiB | 95 ms (±12%, below floor) |
| graft-fuse | 1 | 41 ms (±34%, below floor) | 62 ms (±23%, below floor) | 3.33 s ±2% | 3.33 s ±2% | 200.1 MiB ±1% | 200.1 MiB | 884 | 2591 | 13.1 MiB | 12.7 MiB | 142 ms ±10% |
| graft-fuse | 4 | 49 ms (±14%, below floor) | 70 ms (±18%, below floor) | 3.33 s ±3% | 3.36 s ±11% ⚠ | 801.7 MiB ±1% | 200.4 MiB | 3010 | 8910 | 12.7 MiB | 13.0 MiB | 120 ms ±10% |
| worktree | 1 | 51 ms (±47%, below floor) | 68 ms (±6%, below floor) | 1.87 s ±8% | 1.87 s ±8% | 200.9 MiB ±0% | 200.9 MiB | 1412 | 1428 | 5.5 MiB | 4.3 MiB | 134 ms ±16% ⚠ |
| worktree | 4 | 61 ms (±9%, below floor) | 70 ms (±6%, below floor) | 1.88 s ±6% | 1.92 s ±6% | 803.6 MiB ±0% | 200.9 MiB | 5645 | 5712 | 5.5 MiB | 4.3 MiB | 112 ms ±24% ⚠ |
| clone | 1 | 111 ms ±19% ⚠ | 113 ms ±9% | 1.90 s ±1% | 1.90 s ±1% | 201.7 MiB ±0% | 201.7 MiB | 1625 | 1975 | n/a | n/a | 113 ms ±1% |
| clone | 4 | 82 ms (±26%, below floor) | 105 ms ±4% | 1.91 s ±5% | 1.92 s ±3% | 807.0 MiB ±0% | 201.7 MiB | 6500 | 7900 | n/a | n/a | 89 ms (±5%, below floor) |
| clone-shared | 1 | 75 ms (±10%, below floor) | 77 ms (±12%, below floor) | 1.94 s ±2% | 1.94 s ±2% | 201.0 MiB ±0% | 201.0 MiB | 1443 | 1469 | 5.4 MiB | n/a | 106 ms ±12% ⚠ |
| clone-shared | 4 | 71 ms (±17%, below floor) | 77 ms (±4%, below floor) | 1.92 s ±14% ⚠ | 1.95 s ±13% ⚠ | 804.1 MiB ±0% | 201.0 MiB | 5772 | 5876 | 5.5 MiB | n/a | 81 ms (±29%, below floor) |

## tree-10k (10001 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 204 ms ±8% | 219 ms ±31% ⚠ | 205 ms ±8% | 205 ms ±8% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 18.6 MiB | 13.1 MiB | 340 ms ±8% |
| graft | 4 | 177 ms ±12% ⚠ | 210 ms ±105% ⚠ | 193 ms ±24% ⚠ | 166 ms ±15% ⚠ | 320.9 MiB ±0% | 80.2 MiB | 40.5k | 40.5k | 18.6 MiB | 13.0 MiB | 342 ms ±20% ⚠ |
| graft-fuse | 1 | 53 ms (±8%, below floor) | 60 ms (±12%, below floor) | 58 ms (±10%, below floor) | 58 ms (±10%, below floor) | 80.0 KiB (±0%, below floor) | 80.0 KiB | 7 | 10.1k | 13.1 MiB | 13.2 MiB | 51 ms (±27%, below floor) |
| graft-fuse | 4 | 45 ms (±30%, below floor) | 62 ms (±14%, below floor) | 50 ms (±16%, below floor) | 46 ms (±22%, below floor) | 208.0 KiB (±0%, below floor) | 52.0 KiB | 22 | 40.5k | 12.9 MiB | 13.0 MiB | 42 ms (±21%, below floor) |
| worktree | 1 | 793 ms ±8% | 820 ms ±11% ⚠ | 795 ms ±8% | 795 ms ±8% | 80.2 MiB ±0% | 80.2 MiB | 10.1k | 10.1k | 46.5 MiB | 4.3 MiB | 360 ms ±4% |
| worktree | 4 | 770 ms ±8% | 808 ms ±4% | 775 ms ±6% | 759 ms ±9% | 320.8 MiB ±0% | 80.2 MiB | 40.5k | 40.4k | 46.4 MiB | 4.3 MiB | 349 ms ±4% |
| clone | 1 | 773 ms ±4% | 819 ms ±13% ⚠ | 774 ms ±4% | 774 ms ±4% | 80.4 MiB ±0% | 80.4 MiB | 10.2k | 10.2k | n/a | n/a | 300 ms ±4% |
| clone | 4 | 797 ms ±8% | 839 ms ±21% ⚠ | 809 ms ±7% | 798 ms ±13% ⚠ | 321.6 MiB ±0% | 80.4 MiB | 40.7k | 40.8k | n/a | n/a | 295 ms ±2% |
| clone-shared | 1 | 884 ms ±5% | 938 ms ±1% | 886 ms ±5% | 886 ms ±5% | 80.3 MiB ±0% | 80.3 MiB | 10.1k | 10.1k | 46.3 MiB | n/a | 287 ms ±4% |
| clone-shared | 4 | 883 ms ±13% ⚠ | 959 ms ±10% ⚠ | 911 ms ±11% ⚠ | 879 ms ±13% ⚠ | 321.3 MiB ±0% | 80.3 MiB | 40.6k | 40.6k | 46.2 MiB | n/a | 285 ms ±2% |

## mixed (10009 tracked files)

| method | agents | create (median) | create (p95) | ready, first agent | ready, later agents (median) | disk added, all agents | disk per agent | inodes added | entries added | rss: create | rss: prune | prune (median) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| graft | 1 | 208 ms ±13% ⚠ | 229 ms ±33% ⚠ | 209 ms ±13% ⚠ | 209 ms ±13% ⚠ | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 18.9 MiB | 12.9 MiB | 352 ms ±1% |
| graft | 4 | 183 ms ±20% ⚠ | 236 ms ±188% ⚠ | 227 ms ±9% | 177 ms ±10% ⚠ | 576.9 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 18.9 MiB | 12.9 MiB | 350 ms ±12% ⚠ |
| graft-fuse | 1 | 50 ms (±28%, below floor) | 56 ms (±19%, below floor) | 53 ms (±27%, below floor) | 53 ms (±27%, below floor) | 80.0 KiB (±0%, below floor) | 80.0 KiB | 7 | 10.1k | 12.9 MiB | 13.0 MiB | 41 ms (±18%, below floor) |
| graft-fuse | 4 | 44 ms (±0%, below floor) | 54 ms (±14%, below floor) | 53 ms (±11%, below floor) | 42 ms (±13%, below floor) | 208.0 KiB (±0%, below floor) | 52.0 KiB | 22 | 40.5k | 13.3 MiB | 12.9 MiB | 43 ms (±20%, below floor) |
| worktree | 1 | 879 ms ±7% | 921 ms ±8% | 880 ms ±7% | 880 ms ±7% | 144.2 MiB ±0% | 144.2 MiB | 10.1k | 10.1k | 118.1 MiB | 4.4 MiB | 381 ms ±3% |
| worktree | 4 | 882 ms ±8% | 944 ms ±27% ⚠ | 915 ms ±1% | 872 ms ±12% ⚠ | 576.8 MiB ±0% | 144.2 MiB | 40.5k | 40.5k | 117.8 MiB | 4.4 MiB | 362 ms ±12% ⚠ |
| clone | 1 | 902 ms ±8% | 927 ms ±14% ⚠ | 904 ms ±8% | 904 ms ±8% | 144.3 MiB ±0% | 144.3 MiB | 10.2k | 10.2k | n/a | n/a | 301 ms ±13% ⚠ |
| clone | 4 | 874 ms ±3% | 955 ms ±11% ⚠ | 890 ms ±10% ⚠ | 868 ms ±2% | 577.3 MiB ±0% | 144.3 MiB | 40.6k | 40.6k | n/a | n/a | 291 ms ±13% ⚠ |
| clone-shared | 1 | 995 ms ±2% | 1.04 s ±7% | 996 ms ±2% | 996 ms ±2% | 144.3 MiB ±0% | 144.3 MiB | 10.2k | 10.2k | 118.0 MiB | n/a | 313 ms ±7% |
| clone-shared | 4 | 1.01 s ±14% ⚠ | 1.07 s ±19% ⚠ | 1.04 s ±7% | 1.01 s ±17% ⚠ | 577.3 MiB ±0% | 144.3 MiB | 40.6k | 40.6k | 117.9 MiB | n/a | 296 ms ±20% ⚠ |

## Reproducibility

114 of 183 values are within ±10% across 3 runs (69 outside, marked ⚠). 57 values below the noise floor (100 ms, 1.0 MiB) are shown but not counted.
