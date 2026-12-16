# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 24 | 12 | 16 |
| graft-fuse | 27 | 4 | 21 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 498 ms ±3% | 108 ms ±8% | 4.60× | not like-for-like ⚠ |
| ready, first agent x1 | graft | 694 ms ±13% | 647 ms ±2% | 1.07× | ties ⚠ |
| disk added x1 | graft | 7.7 MiB ±0% | 7.3 MiB ±0% | 1.06× | loses ✗ |
| prune x1 | graft | 74 ms ±7% | 63 ms ±13% | 1.18× | loses ✗ |
| create x4 | graft | 64 ms ±7% | 117 ms ±4% | 0.55× | not like-for-like ⚠ |
| ready, first agent x4 | graft | 683 ms ±8% | 672 ms ±12% | 1.02× | ties ⚠ |
| ready, later agents x4 | graft | 211 ms ±0% | 656 ms ±4% | 0.32× | beats |
| disk added x4 | graft | 29.6 MiB ±0% | 29.1 MiB ±0% | 1.02× | loses ✗ |
| prune x4 | graft | 49 ms ±12% | 54 ms ±0% | 0.90× | beats |
| create x1 | graft-fuse | 555 ms ±8% | 108 ms ±8% | 5.12× | not like-for-like ⚠ |
| ready, first agent x1 | graft-fuse | 744 ms ±8% | 647 ms ±2% | 1.15× | loses ✗ |
| disk added x1 | graft-fuse | 520.0 KiB ±0% | 7.3 MiB ±0% | 0.07× | beats |
| prune x1 | graft-fuse | 22 ms ±12% | 63 ms ±13% | 0.36× | beats |
| create x4 | graft-fuse | 42 ms ±28% | 117 ms ±4% | 0.36× | not like-for-like ⚠ |
| ready, first agent x4 | graft-fuse | 741 ms ±6% | 672 ms ±12% | 1.10× | ties ⚠ |
| ready, later agents x4 | graft-fuse | 221 ms ±12% | 656 ms ±4% | 0.34× | beats |
| disk added x4 | graft-fuse | 668.0 KiB ±0% | 29.1 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 18 ms ±1% | 54 ms ±0% | 0.34× | beats |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 41 ms ±25% | 59 ms ±29% | 0.69× | beats |
| ready, first agent x1 | graft | 1.85 s ±3% | 1.88 s ±5% | 0.98× | ties ⚠ |
| disk added x1 | graft | 201.0 MiB ±0% | 200.9 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 125 ms ±3% | 142 ms ±17% | 0.88× | ties ⚠ |
| create x4 | graft | 44 ms ±42% | 51 ms ±21% | 0.86× | beats |
| ready, first agent x4 | graft | 1.97 s ±2% | 1.87 s ±9% | 1.05× | ties ⚠ |
| ready, later agents x4 | graft | 1.97 s ±2% | 1.89 s ±3% | 1.04× | loses ✗ |
| disk added x4 | graft | 804.1 MiB ±0% | 803.6 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 96 ms ±11% | 112 ms ±0% | 0.86× | beats |
| create x1 | graft-fuse | 44 ms ±3% | 59 ms ±29% | 0.74× | beats |
| ready, first agent x1 | graft-fuse | 3.86 s ±11% | 1.88 s ±5% | 2.05× | loses ✗ |
| disk added x1 | graft-fuse | 203.2 MiB ±0% | 200.9 MiB ±0% | 1.01× | loses ✗ |
| prune x1 | graft-fuse | 139 ms ±7% | 142 ms ±17% | 0.98× | ties ⚠ |
| create x4 | graft-fuse | 46 ms ±4% | 51 ms ±21% | 0.90× | beats |
| ready, first agent x4 | graft-fuse | 3.80 s ±3% | 1.87 s ±9% | 2.04× | loses ✗ |
| ready, later agents x4 | graft-fuse | 3.83 s ±1% | 1.89 s ±3% | 2.02× | loses ✗ |
| disk added x4 | graft-fuse | 802.8 MiB ±0% | 803.6 MiB ±0% | 1.00× | ties ⚠ |
| prune x4 | graft-fuse | 147 ms ±10% | 112 ms ±0% | 1.31× | loses ✗ |
| cargo-build-cold | graft | 489 ms ±8% | 467 ms ±10% | 1.05× | ties ⚠ |
| cargo-build-cold | graft-fuse | 1.24 s ±11% | 467 ms ±10% | 2.66× | loses ✗ |
| cargo-test | graft | 736 ms ±14% | 804 ms ±21% | 0.92× | ties ⚠ |
| cargo-test | graft-fuse | 933 ms ±15% | 804 ms ±21% | 1.16× | ties ⚠ |
| find | graft | 10 ms ±76% | 6 ms ±33% | 1.50× | loses ✗ |
| find | graft-fuse | 25 ms ±22% | 6 ms ±33% | 3.84× | loses ✗ |
| git-commit | graft | 25 ms ±33% | 27 ms ±59% | 0.93× | beats |
| git-commit | graft-fuse | 31 ms ±41% | 27 ms ±59% | 1.12× | loses ✗ |
| git-diff | graft | 14 ms ±32% | 18 ms ±68% | 0.76× | beats |
| git-diff | graft-fuse | 17 ms ±55% | 18 ms ±68% | 0.93× | beats |
| git-status | graft | 18 ms ±55% | 20 ms ±60% | 0.91× | beats |
| git-status | graft-fuse | 36 ms ±75% | 20 ms ±60% | 1.79× | loses ✗ |
| ls-R | graft | 23 ms ±34% | 12 ms ±4% | 1.95× | loses ✗ |
| ls-R | graft-fuse | 23 ms ±4% | 12 ms ±4% | 1.92× | loses ✗ |
| rg | graft | 8 ms ±61% | 8 ms ±31% | 1.05× | loses ✗ |
| rg | graft-fuse | 14 ms ±18% | 8 ms ±31% | 1.81× | loses ✗ |
| write-10k-small | graft | 251 ms ±5% | 251 ms ±6% | 1.00× | ties ⚠ |
| write-10k-small | graft-fuse | 12.19 s ±2% | 251 ms ±6% | 48.46× | loses ✗ |
| write-1gib | graft | 2.48 s ±8% | 2.65 s ±6% | 0.94× | ties ⚠ |
| write-1gib | graft-fuse | 3.32 s ±13% | 2.65 s ±6% | 1.25× | loses ✗ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 213 ms ±1% | 758 ms ±5% | 0.28× | beats |
| ready, first agent x1 | graft | 214 ms ±1% | 759 ms ±5% | 0.28× | beats |
| disk added x1 | graft | 80.2 MiB ±0% | 80.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 348 ms ±9% | 352 ms ±3% | 0.99× | ties ⚠ |
| create x4 | graft | 186 ms ±9% | 735 ms ±3% | 0.25× | beats |
| ready, first agent x4 | graft | 218 ms ±2% | 772 ms ±1% | 0.28× | beats |
| ready, later agents x4 | graft | 184 ms ±7% | 731 ms ±3% | 0.25× | beats |
| disk added x4 | graft | 320.9 MiB ±0% | 320.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 318 ms ±1% | 350 ms ±7% | 0.91× | beats |
| create x1 | graft-fuse | 48 ms ±24% | 758 ms ±5% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 52 ms ±24% | 759 ms ±5% | 0.07× | beats |
| disk added x1 | graft-fuse | 76.0 KiB ±0% | 80.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 43 ms ±15% | 352 ms ±3% | 0.12× | beats |
| create x4 | graft-fuse | 42 ms ±11% | 735 ms ±3% | 0.06× | beats |
| ready, first agent x4 | graft-fuse | 52 ms ±27% | 772 ms ±1% | 0.07× | beats |
| ready, later agents x4 | graft-fuse | 42 ms ±21% | 731 ms ±3% | 0.06× | beats |
| disk added x4 | graft-fuse | 192.0 KiB ±0% | 320.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 39 ms ±12% | 350 ms ±7% | 0.11× | beats |
| find | graft | 8 ms ±6% | 8 ms ±5% | 1.03× | loses ✗ |
| find | graft-fuse | 27 ms ±9% | 8 ms ±5% | 3.38× | loses ✗ |
| git-commit | graft | 52 ms ±53% | 60 ms ±3% | 0.86× | beats |
| git-commit | graft-fuse | 70 ms ±43% | 60 ms ±3% | 1.17× | loses ✗ |
| git-diff | graft | 40 ms ±19% | 36 ms ±40% | 1.11× | loses ✗ |
| git-diff | graft-fuse | 30 ms ±2% | 36 ms ±40% | 0.84× | beats |
| git-status | graft | 42 ms ±45% | 37 ms ±38% | 1.15× | loses ✗ |
| git-status | graft-fuse | 51 ms ±3% | 37 ms ±38% | 1.38× | loses ✗ |
| ls-R | graft | 69 ms ±4% | 69 ms ±6% | 0.99× | beats |
| ls-R | graft-fuse | 73 ms ±25% | 69 ms ±6% | 1.05× | loses ✗ |
| rg | graft | 37 ms ±1% | 38 ms ±14% | 0.95× | beats |
| rg | graft-fuse | 162 ms ±0% | 38 ms ±14% | 4.21× | loses ✗ |
| write-10k-small | graft | 259 ms ±7% | 245 ms ±3% | 1.06× | ties ⚠ |
| write-10k-small | graft-fuse | 11.71 s ±25% | 245 ms ±3% | 47.84× | loses ✗ |
| write-1gib | graft | 2.58 s ±3% | 2.65 s ±15% | 0.97× | ties ⚠ |
| write-1gib | graft-fuse | 3.72 s ±9% | 2.65 s ±15% | 1.40× | loses ✗ |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 235 ms ±8% | 884 ms ±2% | 0.27× | beats |
| ready, first agent x1 | graft | 236 ms ±8% | 886 ms ±2% | 0.27× | beats |
| disk added x1 | graft | 144.2 MiB ±0% | 144.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 345 ms ±6% | 392 ms ±2% | 0.88× | beats |
| create x4 | graft | 190 ms ±6% | 860 ms ±3% | 0.22× | beats |
| ready, first agent x4 | graft | 241 ms ±8% | 885 ms ±9% | 0.27× | beats |
| ready, later agents x4 | graft | 186 ms ±4% | 848 ms ±0% | 0.22× | beats |
| disk added x4 | graft | 576.9 MiB ±0% | 576.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 349 ms ±3% | 384 ms ±6% | 0.91× | beats |
| create x1 | graft-fuse | 51 ms ±20% | 884 ms ±2% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 54 ms ±15% | 886 ms ±2% | 0.06× | beats |
| disk added x1 | graft-fuse | 76.0 KiB ±0% | 144.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 38 ms ±12% | 392 ms ±2% | 0.10× | beats |
| create x4 | graft-fuse | 41 ms ±22% | 860 ms ±3% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 53 ms ±12% | 885 ms ±9% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 44 ms ±15% | 848 ms ±0% | 0.05× | beats |
| disk added x4 | graft-fuse | 192.0 KiB ±0% | 576.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 43 ms ±26% | 384 ms ±6% | 0.11× | beats |

Not like-for-like: `graft new` builds the fixture's shared dependency layer, so on these cells the graft's create installs and a `git worktree add` installs nothing. `ready, first agent` measures the same work on both sides and is the value to read.
- small create x1 (graft)
- small create x4 (graft)
- small create x1 (graft-fuse)
- small create x4 (graft-fuse)
