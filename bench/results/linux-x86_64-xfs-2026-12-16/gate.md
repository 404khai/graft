# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 48 | 9 | 4 |
| graft-fuse | 34 | 5 | 22 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 527 ms ±8% | 109 ms ±0% | 4.84× | not like-for-like ⚠ |
| ready, first agent x1 | graft | 706 ms ±6% | 673 ms ±4% | 1.05× | ties ⚠ |
| disk added x1 | graft | 612.0 KiB ±0% | 7.2 MiB ±0% | 0.08× | beats |
| prune x1 | graft | 72 ms ±20% | 68 ms ±8% | 1.07× | loses ✗ |
| create x4 | graft | 69 ms ±21% | 115 ms ±3% | 0.60× | not like-for-like ⚠ |
| ready, first agent x4 | graft | 689 ms ±6% | 695 ms ±2% | 0.99× | ties ⚠ |
| ready, later agents x4 | graft | 236 ms ±5% | 674 ms ±1% | 0.35× | beats |
| disk added x4 | graft | 2.6 MiB ±0% | 30.4 MiB ±0% | 0.09× | beats |
| prune x4 | graft | 59 ms ±23% | 72 ms ±0% | 0.82× | beats |
| create x1 | graft-fuse | 545 ms ±2% | 109 ms ±0% | 5.00× | not like-for-like ⚠ |
| ready, first agent x1 | graft-fuse | 719 ms ±3% | 673 ms ±4% | 1.07× | loses ✗ |
| disk added x1 | graft-fuse | 540.0 KiB ±6% | 7.2 MiB ±0% | 0.07× | beats |
| prune x1 | graft-fuse | 19 ms ±16% | 68 ms ±8% | 0.28× | beats |
| create x4 | graft-fuse | 38 ms ±11% | 115 ms ±3% | 0.33× | not like-for-like ⚠ |
| ready, first agent x4 | graft-fuse | 762 ms ±2% | 695 ms ±2% | 1.10× | loses ✗ |
| ready, later agents x4 | graft-fuse | 209 ms ±3% | 674 ms ±1% | 0.31× | beats |
| disk added x4 | graft-fuse | 594.0 KiB ±0% | 30.4 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 15 ms ±18% | 72 ms ±0% | 0.21× | beats |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 36 ms ±15% | 39 ms ±10% | 0.94× | beats |
| ready, first agent x1 | graft | 1.86 s ±8% | 1.91 s ±3% | 0.98× | ties ⚠ |
| disk added x1 | graft | 199.4 MiB ±0% | 200.3 MiB ±0% | 1.00× | beats |
| prune x1 | graft | 95 ms ±10% | 96 ms ±6% | 0.99× | beats |
| create x4 | graft | 38 ms ±14% | 41 ms ±5% | 0.92× | beats |
| ready, first agent x4 | graft | 1.85 s ±8% | 1.88 s ±2% | 0.98× | ties ⚠ |
| ready, later agents x4 | graft | 1.83 s ±1% | 1.91 s ±1% | 0.96× | beats |
| disk added x4 | graft | 799.2 MiB ±0% | 802.6 MiB ±0% | 1.00× | beats |
| prune x4 | graft | 91 ms ±22% | 109 ms ±13% | 0.83× | ties ⚠ |
| create x1 | graft-fuse | 43 ms ±2% | 39 ms ±10% | 1.11× | loses ✗ |
| ready, first agent x1 | graft-fuse | 4.08 s ±4% | 1.91 s ±3% | 2.14× | loses ✗ |
| disk added x1 | graft-fuse | 203.6 MiB ±0% | 200.3 MiB ±0% | 1.02× | loses ✗ |
| prune x1 | graft-fuse | 101 ms ±7% | 96 ms ±6% | 1.05× | ties ⚠ |
| create x4 | graft-fuse | 38 ms ±15% | 41 ms ±5% | 0.91× | beats |
| ready, first agent x4 | graft-fuse | 4.03 s ±8% | 1.88 s ±2% | 2.14× | loses ✗ |
| ready, later agents x4 | graft-fuse | 4.02 s ±2% | 1.91 s ±1% | 2.10× | loses ✗ |
| disk added x4 | graft-fuse | 805.4 MiB ±0% | 802.6 MiB ±0% | 1.00× | ties ⚠ |
| prune x4 | graft-fuse | 106 ms ±7% | 109 ms ±13% | 0.97× | ties ⚠ |
| cargo-build-cold | graft | 467 ms ±11% | 484 ms ±1% | 0.96× | ties ⚠ |
| cargo-build-cold | graft-fuse | 1.24 s ±1% | 484 ms ±1% | 2.57× | loses ✗ |
| cargo-test | graft | 791 ms ±4% | 827 ms ±24% | 0.96× | ties ⚠ |
| cargo-test | graft-fuse | 1.03 s ±32% | 827 ms ±24% | 1.25× | ties ⚠ |
| find | graft | 7 ms ±53% | 9 ms ±60% | 0.77× | beats |
| find | graft-fuse | 25 ms ±4% | 9 ms ±60% | 2.65× | loses ✗ |
| git-commit | graft | 31 ms ±28% | 27 ms ±69% | 1.15× | loses ✗ |
| git-commit | graft-fuse | 31 ms ±33% | 27 ms ±69% | 1.17× | loses ✗ |
| git-diff | graft | 14 ms ±8% | 17 ms ±73% | 0.83× | beats |
| git-diff | graft-fuse | 18 ms ±67% | 17 ms ±73% | 1.06× | loses ✗ |
| git-status | graft | 15 ms ±3% | 19 ms ±66% | 0.80× | beats |
| git-status | graft-fuse | 27 ms ±34% | 19 ms ±66% | 1.41× | loses ✗ |
| ls-R | graft | 12 ms ±1% | 14 ms ±28% | 0.85× | beats |
| ls-R | graft-fuse | 22 ms ±0% | 14 ms ±28% | 1.58× | loses ✗ |
| rg | graft | 10 ms ±11% | 8 ms ±21% | 1.29× | loses ✗ |
| rg | graft-fuse | 13 ms ±29% | 8 ms ±21% | 1.71× | loses ✗ |
| write-10k-small | graft | 252 ms ±2% | 273 ms ±2% | 0.92× | beats |
| write-10k-small | graft-fuse | 11.08 s ±17% | 273 ms ±2% | 40.55× | loses ✗ |
| write-1gib | graft | 1.48 s ±7% | 1.59 s ±36% | 0.93× | ties ⚠ |
| write-1gib | graft-fuse | 2.85 s ±45% | 1.59 s ±36% | 1.79× | ties ⚠ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 297 ms ±5% | 781 ms ±0% | 0.38× | beats |
| ready, first agent x1 | graft | 298 ms ±5% | 783 ms ±0% | 0.38× | beats |
| disk added x1 | graft | 5.5 MiB ±0% | 84.4 MiB ±0% | 0.06× | beats |
| prune x1 | graft | 447 ms ±6% | 517 ms ±3% | 0.86× | beats |
| create x4 | graft | 280 ms ±2% | 761 ms ±2% | 0.37× | beats |
| ready, first agent x4 | graft | 320 ms ±6% | 802 ms ±2% | 0.40× | beats |
| ready, later agents x4 | graft | 277 ms ±3% | 760 ms ±3% | 0.36× | beats |
| disk added x4 | graft | 24.1 MiB ±0% | 339.8 MiB ±0% | 0.07× | beats |
| prune x4 | graft | 443 ms ±1% | 547 ms ±5% | 0.81× | beats |
| create x1 | graft-fuse | 36 ms ±6% | 781 ms ±0% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 40 ms ±0% | 783 ms ±0% | 0.05× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 84.4 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 40 ms ±7% | 517 ms ±3% | 0.08× | beats |
| create x4 | graft-fuse | 36 ms ±5% | 761 ms ±2% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 47 ms ±8% | 802 ms ±2% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 37 ms ±11% | 760 ms ±3% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 339.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 39 ms ±3% | 547 ms ±5% | 0.07× | beats |
| find | graft | 6 ms ±2% | 6 ms ±9% | 0.91× | beats |
| find | graft-fuse | 24 ms ±7% | 6 ms ±9% | 3.75× | loses ✗ |
| git-commit | graft | 53 ms ±63% | 45 ms ±19% | 1.18× | loses ✗ |
| git-commit | graft-fuse | 51 ms ±1% | 45 ms ±19% | 1.13× | loses ✗ |
| git-diff | graft | 26 ms ±1% | 27 ms ±2% | 0.96× | beats |
| git-diff | graft-fuse | 27 ms ±35% | 27 ms ±2% | 1.00× | beats |
| git-status | graft | 34 ms ±7% | 41 ms ±22% | 0.84× | beats |
| git-status | graft-fuse | 46 ms ±6% | 41 ms ±22% | 1.11× | loses ✗ |
| ls-R | graft | 69 ms ±4% | 73 ms ±13% | 0.94× | beats |
| ls-R | graft-fuse | 77 ms ±18% | 73 ms ±13% | 1.05× | loses ✗ |
| rg | graft | 38 ms ±6% | 41 ms ±10% | 0.92× | beats |
| rg | graft-fuse | 150 ms ±6% | 41 ms ±10% | 3.65× | loses ✗ |
| write-10k-small | graft | 269 ms ±7% | 254 ms ±5% | 1.06× | ties ⚠ |
| write-10k-small | graft-fuse | 10.71 s ±2% | 254 ms ±5% | 42.22× | loses ✗ |
| write-1gib | graft | 1.43 s ±0% | 2.24 s ±17% | 0.64× | beats |
| write-1gib | graft-fuse | 3.87 s ±30% | 2.24 s ±17% | 1.73× | loses ✗ |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 297 ms ±1% | 887 ms ±9% | 0.33× | beats |
| ready, first agent x1 | graft | 298 ms ±1% | 888 ms ±9% | 0.34× | beats |
| disk added x1 | graft | 5.5 MiB ±0% | 148.4 MiB ±0% | 0.04× | beats |
| prune x1 | graft | 430 ms ±0% | 554 ms ±6% | 0.78× | beats |
| create x4 | graft | 287 ms ±7% | 833 ms ±4% | 0.34× | beats |
| ready, first agent x4 | graft | 302 ms ±6% | 847 ms ±8% | 0.36× | beats |
| ready, later agents x4 | graft | 287 ms ±9% | 834 ms ±4% | 0.34× | beats |
| disk added x4 | graft | 24.2 MiB ±0% | 595.8 MiB ±0% | 0.04× | beats |
| prune x4 | graft | 442 ms ±9% | 568 ms ±2% | 0.78× | beats |
| create x1 | graft-fuse | 46 ms ±18% | 887 ms ±9% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 48 ms ±16% | 888 ms ±9% | 0.05× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 148.4 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 45 ms ±16% | 554 ms ±6% | 0.08× | beats |
| create x4 | graft-fuse | 41 ms ±27% | 833 ms ±4% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 48 ms ±30% | 847 ms ±8% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 44 ms ±21% | 834 ms ±4% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 595.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 44 ms ±11% | 568 ms ±2% | 0.08× | beats |

## deep

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 381 ms ±2% | 894 ms ±1% | 0.43× | beats |
| ready, first agent x1 | graft | 382 ms ±2% | 895 ms ±1% | 0.43× | beats |
| disk added x1 | graft | 7.0 MiB ±0% | 85.9 MiB ±0% | 0.08× | beats |
| prune x1 | graft | 432 ms ±4% | 699 ms ±16% | 0.62× | beats |
| create x4 | graft | 388 ms ±10% | 871 ms ±5% | 0.45× | beats |
| ready, first agent x4 | graft | 377 ms ±8% | 860 ms ±2% | 0.44× | beats |
| ready, later agents x4 | graft | 392 ms ±10% | 874 ms ±6% | 0.45× | beats |
| disk added x4 | graft | 30.3 MiB ±0% | 346.0 MiB ±0% | 0.09× | beats |
| prune x4 | graft | 461 ms ±2% | 645 ms ±7% | 0.71× | beats |
| create x1 | graft-fuse | 41 ms ±20% | 894 ms ±1% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 44 ms ±12% | 895 ms ±1% | 0.05× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 85.9 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 42 ms ±17% | 699 ms ±16% | 0.06× | beats |
| create x4 | graft-fuse | 40 ms ±28% | 871 ms ±5% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 50 ms ±6% | 860 ms ±2% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 42 ms ±23% | 874 ms ±6% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 346.0 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 44 ms ±13% | 645 ms ±7% | 0.07× | beats |

Not like-for-like: `graft new` builds the fixture's shared dependency layer, so on these cells the graft's create installs and a `git worktree add` installs nothing. `ready, first agent` measures the same work on both sides and is the value to read.
- small create x1 (graft)
- small create x4 (graft)
- small create x1 (graft-fuse)
- small create x4 (graft-fuse)
