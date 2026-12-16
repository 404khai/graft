# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Run: 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 19 | 16 | 10 |
| graft-fuse | 26 | 6 | 13 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 530 ms ±9% | 132 ms ±24% | 4.03× | not like-for-like ⚠ |
| ready, first agent x1 | graft | 706 ms ±14% | 716 ms ±8% | 0.99× | ties ⚠ |
| disk added x1 | graft | 7.7 MiB ±0% | 7.3 MiB ±0% | 1.06× | loses ✗ |
| prune x1 | graft | 75 ms ±36% | 85 ms ±32% | 0.88× | beats |
| create x4 | graft | 55 ms ±39% | 140 ms ±15% | 0.39× | not like-for-like ⚠ |
| ready, first agent x4 | graft | 740 ms ±18% | 706 ms ±7% | 1.05× | ties ⚠ |
| ready, later agents x4 | graft | 235 ms ±16% | 712 ms ±11% | 0.33× | beats |
| disk added x4 | graft | 29.6 MiB ±0% | 29.1 MiB ±0% | 1.02× | loses ✗ |
| prune x4 | graft | 45 ms ±13% | 60 ms ±17% | 0.75× | beats |
| create x1 | graft-fuse | 576 ms ±7% | 132 ms ±24% | 4.38× | not like-for-like ⚠ |
| ready, first agent x1 | graft-fuse | 752 ms ±4% | 716 ms ±8% | 1.05× | ties ⚠ |
| disk added x1 | graft-fuse | 524.0 KiB ±0% | 7.3 MiB ±0% | 0.07× | beats |
| prune x1 | graft-fuse | 24 ms ±26% | 85 ms ±32% | 0.28× | beats |
| create x4 | graft-fuse | 47 ms ±3% | 140 ms ±15% | 0.33× | not like-for-like ⚠ |
| ready, first agent x4 | graft-fuse | 795 ms ±7% | 706 ms ±7% | 1.13× | loses ✗ |
| ready, later agents x4 | graft-fuse | 238 ms ±13% | 712 ms ±11% | 0.33× | beats |
| disk added x4 | graft-fuse | 684.0 KiB ±0% | 29.1 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 21 ms ±21% | 60 ms ±17% | 0.36× | beats |

## medium

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| build-cold | graft | 925 ms ±1% | 910 ms ±5% | 1.02× | ties ⚠ |
| build-cold | graft-fuse | 1.93 s ±4% | 910 ms ±5% | 2.12× | loses ✗ |
| find | graft | 21 ms ±7% | 21 ms ±15% | 1.00× | beats |
| find | graft-fuse | 142 ms ±30% | 21 ms ±15% | 6.79× | loses ✗ |
| git-commit | graft | 67 ms ±60% | 65 ms ±58% | 1.03× | loses ✗ |
| git-commit | graft-fuse | 67 ms ±9% | 65 ms ±58% | 1.02× | loses ✗ |
| git-diff | graft | 28 ms ±76% | 44 ms ±44% | 0.65× | beats |
| git-diff | graft-fuse | 33 ms ±23% | 44 ms ±44% | 0.76× | beats |
| git-status | graft | 58 ms ±24% | 80 ms ±42% | 0.73× | beats |
| git-status | graft-fuse | 84 ms ±14% | 80 ms ±42% | 1.06× | loses ✗ |
| ls-R | graft | 234 ms ±14% | 212 ms ±6% | 1.10× | ties ⚠ |
| ls-R | graft-fuse | 448 ms ±33% | 212 ms ±6% | 2.12× | loses ✗ |
| rebuild | graft | 268 ms ±10% | 262 ms ±5% | 1.02× | ties ⚠ |
| rebuild | graft-fuse | 346 ms ±16% | 262 ms ±5% | 1.32× | loses ✗ |
| rg | graft | 59 ms ±11% | 57 ms ±12% | 1.03× | loses ✗ |
| rg | graft-fuse | 289 ms ±5% | 57 ms ±12% | 5.07× | loses ✗ |
| test | graft | 180 ms ±4% | 210 ms ±25% | 0.86× | ties ⚠ |
| test | graft-fuse | 206 ms ±22% | 210 ms ±25% | 0.98× | ties ⚠ |
| write-10k-small | graft | 257 ms ±5% | 247 ms ±5% | 1.04× | ties ⚠ |
| write-10k-small | graft-fuse | 5.41 s ±14% | 247 ms ±5% | 21.90× | loses ✗ |
| write-1gib | graft | 2.67 s ±8% | 2.76 s ±4% | 0.97× | ties ⚠ |
| write-1gib | graft-fuse | 4.52 s ±9% | 2.76 s ±4% | 1.64× | loses ✗ |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 45 ms ±23% | 51 ms ±47% | 0.89× | beats |
| ready, first agent x1 | graft | 1.87 s ±10% | 1.87 s ±8% | 1.00× | ties ⚠ |
| disk added x1 | graft | 201.0 MiB ±0% | 200.9 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 124 ms ±5% | 134 ms ±16% | 0.92× | ties ⚠ |
| create x4 | graft | 42 ms ±50% | 61 ms ±9% | 0.68× | beats |
| ready, first agent x4 | graft | 1.89 s ±7% | 1.88 s ±6% | 1.01× | ties ⚠ |
| ready, later agents x4 | graft | 1.88 s ±10% | 1.92 s ±6% | 0.98× | ties ⚠ |
| disk added x4 | graft | 804.1 MiB ±0% | 803.6 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 95 ms ±12% | 112 ms ±24% | 0.85× | ties ⚠ |
| create x1 | graft-fuse | 41 ms ±34% | 51 ms ±47% | 0.80× | beats |
| ready, first agent x1 | graft-fuse | 3.33 s ±2% | 1.87 s ±8% | 1.78× | loses ✗ |
| disk added x1 | graft-fuse | 200.1 MiB ±1% | 200.9 MiB ±0% | 1.00× | ties ⚠ |
| prune x1 | graft-fuse | 142 ms ±10% | 134 ms ±16% | 1.06× | ties ⚠ |
| create x4 | graft-fuse | 49 ms ±14% | 61 ms ±9% | 0.80× | beats |
| ready, first agent x4 | graft-fuse | 3.33 s ±3% | 1.88 s ±6% | 1.77× | loses ✗ |
| ready, later agents x4 | graft-fuse | 3.36 s ±11% | 1.92 s ±6% | 1.75× | loses ✗ |
| disk added x4 | graft-fuse | 801.7 MiB ±1% | 803.6 MiB ±0% | 1.00× | ties ⚠ |
| prune x4 | graft-fuse | 120 ms ±10% | 112 ms ±24% | 1.07× | ties ⚠ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 204 ms ±8% | 793 ms ±8% | 0.26× | beats |
| ready, first agent x1 | graft | 205 ms ±8% | 795 ms ±8% | 0.26× | beats |
| disk added x1 | graft | 80.2 MiB ±0% | 80.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 340 ms ±8% | 360 ms ±4% | 0.94× | ties ⚠ |
| create x4 | graft | 177 ms ±12% | 770 ms ±8% | 0.23× | beats |
| ready, first agent x4 | graft | 193 ms ±24% | 775 ms ±6% | 0.25× | beats |
| ready, later agents x4 | graft | 166 ms ±15% | 759 ms ±9% | 0.22× | beats |
| disk added x4 | graft | 320.9 MiB ±0% | 320.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 342 ms ±20% | 349 ms ±4% | 0.98× | ties ⚠ |
| create x1 | graft-fuse | 52 ms ±8% | 793 ms ±8% | 0.07× | beats |
| ready, first agent x1 | graft-fuse | 58 ms ±10% | 795 ms ±8% | 0.07× | beats |
| disk added x1 | graft-fuse | 80.0 KiB ±0% | 80.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 51 ms ±27% | 360 ms ±4% | 0.14× | beats |
| create x4 | graft-fuse | 45 ms ±30% | 770 ms ±8% | 0.06× | beats |
| ready, first agent x4 | graft-fuse | 50 ms ±16% | 775 ms ±6% | 0.07× | beats |
| ready, later agents x4 | graft-fuse | 46 ms ±22% | 759 ms ±9% | 0.06× | beats |
| disk added x4 | graft-fuse | 208.0 KiB ±0% | 320.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 42 ms ±21% | 349 ms ±4% | 0.12× | beats |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 208 ms ±13% | 878 ms ±7% | 0.24× | beats |
| ready, first agent x1 | graft | 209 ms ±13% | 880 ms ±7% | 0.24× | beats |
| disk added x1 | graft | 144.2 MiB ±0% | 144.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 352 ms ±1% | 381 ms ±3% | 0.92× | beats |
| create x4 | graft | 183 ms ±20% | 882 ms ±8% | 0.21× | beats |
| ready, first agent x4 | graft | 227 ms ±9% | 915 ms ±1% | 0.25× | beats |
| ready, later agents x4 | graft | 177 ms ±10% | 872 ms ±12% | 0.20× | beats |
| disk added x4 | graft | 576.9 MiB ±0% | 576.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 350 ms ±12% | 362 ms ±12% | 0.97× | ties ⚠ |
| create x1 | graft-fuse | 50 ms ±29% | 878 ms ±7% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 53 ms ±27% | 880 ms ±7% | 0.06× | beats |
| disk added x1 | graft-fuse | 80.0 KiB ±0% | 144.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 41 ms ±18% | 381 ms ±3% | 0.11× | beats |
| create x4 | graft-fuse | 44 ms ±0% | 882 ms ±8% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 53 ms ±11% | 915 ms ±1% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 42 ms ±13% | 872 ms ±12% | 0.05× | beats |
| disk added x4 | graft-fuse | 208.0 KiB ±0% | 576.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 43 ms ±20% | 362 ms ±12% | 0.12× | beats |

Not like-for-like: `graft new` builds the fixture's shared dependency layer, so on these cells the graft's create installs and a `git worktree add` installs nothing. `ready, first agent` measures the same work on both sides and is the value to read.
- small create x1 (graft)
- small create x4 (graft)
- small create x1 (graft-fuse)
- small create x4 (graft-fuse)
