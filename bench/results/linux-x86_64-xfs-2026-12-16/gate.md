# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Run: 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 40 | 20 | 12 |
| graft-fuse | 35 | 7 | 30 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 525 ms ±8% | 118 ms ±19% | 4.44× | not like-for-like ⚠ |
| ready, first agent x1 | graft | 691 ms ±4% | 679 ms ±14% | 1.02× | ties ⚠ |
| disk added x1 | graft | 644.0 KiB ±0% | 7.3 MiB ±0% | 0.09× | beats |
| prune x1 | graft | 70 ms ±21% | 89 ms ±23% | 0.79× | beats |
| create x4 | graft | 76 ms ±31% | 120 ms ±12% | 0.64× | not like-for-like ⚠ |
| ready, first agent x4 | graft | 700 ms ±19% | 671 ms ±7% | 1.04× | ties ⚠ |
| ready, later agents x4 | graft | 253 ms ±2% | 658 ms ±5% | 0.38× | beats |
| disk added x4 | graft | 2.5 MiB ±1% | 30.4 MiB ±0% | 0.08× | beats |
| prune x4 | graft | 63 ms ±16% | 84 ms ±30% | 0.75× | beats |
| create x1 | graft-fuse | 568 ms ±6% | 118 ms ±19% | 4.79× | not like-for-like ⚠ |
| ready, first agent x1 | graft-fuse | 759 ms ±6% | 679 ms ±14% | 1.12× | ties ⚠ |
| disk added x1 | graft-fuse | 500.0 KiB ±6% | 7.3 MiB ±0% | 0.07× | beats |
| prune x1 | graft-fuse | 18 ms ±5% | 89 ms ±23% | 0.20× | beats |
| create x4 | graft-fuse | 38 ms ±40% | 120 ms ±12% | 0.31× | not like-for-like ⚠ |
| ready, first agent x4 | graft-fuse | 743 ms ±7% | 671 ms ±7% | 1.11× | loses ✗ |
| ready, later agents x4 | graft-fuse | 214 ms ±11% | 658 ms ±5% | 0.33× | beats |
| disk added x4 | graft-fuse | 754.0 KiB ±4% | 30.4 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 15 ms ±48% | 84 ms ±30% | 0.18× | beats |

## medium

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| build-cold | graft | 812 ms ±5% | 911 ms ±13% | 0.89× | ties ⚠ |
| build-cold | graft-fuse | 1.78 s ±5% | 911 ms ±13% | 1.95× | loses ✗ |
| find | graft | 15 ms ±8% | 18 ms ±18% | 0.80× | beats |
| find | graft-fuse | 131 ms ±59% | 18 ms ±18% | 7.17× | loses ✗ |
| git-commit | graft | 68 ms ±29% | 50 ms ±10% | 1.34× | loses ✗ |
| git-commit | graft-fuse | 62 ms ±16% | 50 ms ±10% | 1.23× | loses ✗ |
| git-diff | graft | 30 ms ±8% | 31 ms ±7% | 0.96× | beats |
| git-diff | graft-fuse | 30 ms ±10% | 31 ms ±7% | 0.97× | beats |
| git-status | graft | 48 ms ±45% | 45 ms ±14% | 1.06× | loses ✗ |
| git-status | graft-fuse | 87 ms ±9% | 45 ms ±14% | 1.92× | loses ✗ |
| ls-R | graft | 204 ms ±0% | 224 ms ±23% | 0.91× | ties ⚠ |
| ls-R | graft-fuse | 427 ms ±22% | 224 ms ±23% | 1.91× | loses ✗ |
| rebuild | graft | 277 ms ±23% | 278 ms ±13% | 0.99× | ties ⚠ |
| rebuild | graft-fuse | 353 ms ±13% | 278 ms ±13% | 1.27× | loses ✗ |
| rg | graft | 61 ms ±18% | 70 ms ±16% | 0.88× | beats |
| rg | graft-fuse | 291 ms ±7% | 70 ms ±16% | 4.17× | loses ✗ |
| test | graft | 180 ms ±7% | 193 ms ±3% | 0.93× | ties ⚠ |
| test | graft-fuse | 203 ms ±25% | 193 ms ±3% | 1.05× | ties ⚠ |
| write-10k-small | graft | 265 ms ±4% | 276 ms ±12% | 0.96× | ties ⚠ |
| write-10k-small | graft-fuse | 5.39 s ±25% | 276 ms ±12% | 19.54× | loses ✗ |
| write-1gib | graft | 1.45 s ±16% | 1.59 s ±17% | 0.91× | ties ⚠ |
| write-1gib | graft-fuse | 2.86 s ±10% | 1.59 s ±17% | 1.80× | loses ✗ |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 34 ms ±44% | 62 ms ±29% | 0.54× | beats |
| ready, first agent x1 | graft | 1.83 s ±1% | 1.83 s ±3% | 1.00× | ties ⚠ |
| disk added x1 | graft | 199.3 MiB ±0% | 200.4 MiB ±0% | 0.99× | beats |
| prune x1 | graft | 106 ms ±20% | 121 ms ±23% | 0.87× | ties ⚠ |
| create x4 | graft | 38 ms ±36% | 46 ms ±23% | 0.84× | beats |
| ready, first agent x4 | graft | 1.78 s ±14% | 1.80 s ±10% | 0.99× | ties ⚠ |
| ready, later agents x4 | graft | 1.86 s ±7% | 1.82 s ±4% | 1.02× | ties ⚠ |
| disk added x4 | graft | 799.1 MiB ±0% | 802.5 MiB ±0% | 1.00× | beats |
| prune x4 | graft | 114 ms ±11% | 121 ms ±17% | 0.94× | ties ⚠ |
| create x1 | graft-fuse | 39 ms ±41% | 62 ms ±29% | 0.63× | beats |
| ready, first agent x1 | graft-fuse | 3.33 s ±3% | 1.83 s ±3% | 1.82× | loses ✗ |
| disk added x1 | graft-fuse | 200.9 MiB ±1% | 200.4 MiB ±0% | 1.00× | ties ⚠ |
| prune x1 | graft-fuse | 114 ms ±18% | 121 ms ±23% | 0.94× | ties ⚠ |
| create x4 | graft-fuse | 39 ms ±20% | 46 ms ±23% | 0.86× | beats |
| ready, first agent x4 | graft-fuse | 3.52 s ±5% | 1.80 s ±10% | 1.96× | loses ✗ |
| ready, later agents x4 | graft-fuse | 3.35 s ±2% | 1.82 s ±4% | 1.84× | loses ✗ |
| disk added x4 | graft-fuse | 802.5 MiB ±0% | 802.5 MiB ±0% | 1.00× | ties ⚠ |
| prune x4 | graft-fuse | 103 ms ±5% | 121 ms ±17% | 0.85× | ties ⚠ |
| cargo-build-cold | graft | 511 ms ±11% | 468 ms ±6% | 1.09× | ties ⚠ |
| cargo-build-cold | graft-fuse | 1.02 s ±12% | 468 ms ±6% | 2.18× | loses ✗ |
| cargo-test | graft | 717 ms ±12% | 803 ms ±27% | 0.89× | ties ⚠ |
| cargo-test | graft-fuse | 882 ms ±27% | 803 ms ±27% | 1.10× | ties ⚠ |
| find | graft | 7 ms ±83% | 7 ms ±100% | 1.04× | loses ✗ |
| find | graft-fuse | 19 ms ±25% | 7 ms ±100% | 2.79× | loses ✗ |
| git-commit | graft | 26 ms ±32% | 20 ms ±81% | 1.31× | loses ✗ |
| git-commit | graft-fuse | 31 ms ±18% | 20 ms ±81% | 1.54× | loses ✗ |
| git-diff | graft | 13 ms ±27% | 13 ms ±72% | 1.00× | beats |
| git-diff | graft-fuse | 18 ms ±38% | 13 ms ±72% | 1.37× | loses ✗ |
| git-status | graft | 17 ms ±26% | 14 ms ±61% | 1.26× | loses ✗ |
| git-status | graft-fuse | 25 ms ±82% | 14 ms ±61% | 1.85× | loses ✗ |
| ls-R | graft | 13 ms ±21% | 12 ms ±7% | 1.10× | loses ✗ |
| ls-R | graft-fuse | 17 ms ±30% | 12 ms ±7% | 1.39× | loses ✗ |
| rg | graft | 8 ms ±49% | 7 ms ±54% | 1.13× | loses ✗ |
| rg | graft-fuse | 12 ms ±15% | 7 ms ±54% | 1.84× | loses ✗ |
| write-10k-small | graft | 267 ms ±11% | 266 ms ±21% | 1.00× | ties ⚠ |
| write-10k-small | graft-fuse | 5.80 s ±8% | 266 ms ±21% | 21.84× | loses ✗ |
| write-1gib | graft | 1.48 s ±9% | 1.54 s ±16% | 0.96× | ties ⚠ |
| write-1gib | graft-fuse | 2.84 s ±20% | 1.54 s ±16% | 1.84× | loses ✗ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 286 ms ±4% | 750 ms ±4% | 0.38× | beats |
| ready, first agent x1 | graft | 287 ms ±4% | 751 ms ±4% | 0.38× | beats |
| disk added x1 | graft | 5.4 MiB ±0% | 84.3 MiB ±0% | 0.06× | beats |
| prune x1 | graft | 474 ms ±8% | 550 ms ±17% | 0.86× | ties ⚠ |
| create x4 | graft | 262 ms ±7% | 764 ms ±11% | 0.34× | beats |
| ready, first agent x4 | graft | 296 ms ±3% | 792 ms ±8% | 0.37× | beats |
| ready, later agents x4 | graft | 259 ms ±11% | 765 ms ±13% | 0.34× | beats |
| disk added x4 | graft | 24.0 MiB ±0% | 339.7 MiB ±0% | 0.07× | beats |
| prune x4 | graft | 462 ms ±6% | 546 ms ±9% | 0.85× | beats |
| create x1 | graft-fuse | 49 ms ±13% | 750 ms ±4% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 50 ms ±19% | 751 ms ±4% | 0.07× | beats |
| disk added x1 | graft-fuse | 64.0 KiB ±0% | 84.3 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 40 ms ±15% | 550 ms ±17% | 0.07× | beats |
| create x4 | graft-fuse | 45 ms ±15% | 764 ms ±11% | 0.06× | beats |
| ready, first agent x4 | graft-fuse | 51 ms ±19% | 792 ms ±8% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 43 ms ±38% | 765 ms ±13% | 0.06× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 339.7 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 39 ms ±22% | 546 ms ±9% | 0.07× | beats |
| find | graft | 6 ms ±56% | 6 ms ±52% | 1.03× | loses ✗ |
| find | graft-fuse | 23 ms ±12% | 6 ms ±52% | 3.70× | loses ✗ |
| git-commit | graft | 63 ms ±16% | 46 ms ±54% | 1.39× | loses ✗ |
| git-commit | graft-fuse | 50 ms ±32% | 46 ms ±54% | 1.10× | loses ✗ |
| git-diff | graft | 38 ms ±25% | 27 ms ±16% | 1.41× | loses ✗ |
| git-diff | graft-fuse | 28 ms ±19% | 27 ms ±16% | 1.06× | loses ✗ |
| git-status | graft | 41 ms ±50% | 41 ms ±146% | 1.00× | loses ✗ |
| git-status | graft-fuse | 49 ms ±21% | 41 ms ±146% | 1.20× | loses ✗ |
| ls-R | graft | 70 ms ±6% | 67 ms ±10% | 1.05× | loses ✗ |
| ls-R | graft-fuse | 72 ms ±13% | 67 ms ±10% | 1.08× | loses ✗ |
| rg | graft | 38 ms ±24% | 40 ms ±16% | 0.96× | beats |
| rg | graft-fuse | 149 ms ±10% | 40 ms ±16% | 3.77× | loses ✗ |
| write-10k-small | graft | 302 ms ±14% | 266 ms ±4% | 1.13× | ties ⚠ |
| write-10k-small | graft-fuse | 4.77 s ±27% | 266 ms ±4% | 17.93× | loses ✗ |
| write-1gib | graft | 1.38 s ±10% | 1.48 s ±11% | 0.93× | ties ⚠ |
| write-1gib | graft-fuse | 2.72 s ±22% | 1.48 s ±11% | 1.84× | loses ✗ |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 292 ms ±3% | 842 ms ±5% | 0.35× | beats |
| ready, first agent x1 | graft | 292 ms ±4% | 843 ms ±5% | 0.35× | beats |
| disk added x1 | graft | 5.4 MiB ±0% | 148.3 MiB ±0% | 0.04× | beats |
| prune x1 | graft | 487 ms ±8% | 566 ms ±11% | 0.86× | beats |
| create x4 | graft | 266 ms ±1% | 814 ms ±4% | 0.33× | beats |
| ready, first agent x4 | graft | 296 ms ±4% | 829 ms ±2% | 0.36× | beats |
| ready, later agents x4 | graft | 262 ms ±1% | 815 ms ±5% | 0.32× | beats |
| disk added x4 | graft | 24.0 MiB ±0% | 595.7 MiB ±0% | 0.04× | beats |
| prune x4 | graft | 445 ms ±4% | 552 ms ±12% | 0.80× | beats |
| create x1 | graft-fuse | 50 ms ±18% | 842 ms ±5% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 52 ms ±19% | 843 ms ±5% | 0.06× | beats |
| disk added x1 | graft-fuse | 64.0 KiB ±0% | 148.3 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 49 ms ±28% | 566 ms ±11% | 0.09× | beats |
| create x4 | graft-fuse | 41 ms ±21% | 814 ms ±4% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 57 ms ±20% | 829 ms ±2% | 0.07× | beats |
| ready, later agents x4 | graft-fuse | 44 ms ±11% | 815 ms ±5% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 595.7 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 42 ms ±23% | 552 ms ±12% | 0.08× | beats |

## deep

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 356 ms ±2% | 883 ms ±2% | 0.40× | beats |
| ready, first agent x1 | graft | 357 ms ±2% | 884 ms ±2% | 0.40× | beats |
| disk added x1 | graft | 6.9 MiB ±0% | 85.9 MiB ±0% | 0.08× | beats |
| prune x1 | graft | 473 ms ±2% | 727 ms ±5% | 0.65× | beats |
| create x4 | graft | 327 ms ±3% | 860 ms ±6% | 0.38× | beats |
| ready, first agent x4 | graft | 364 ms ±1% | 894 ms ±5% | 0.41× | beats |
| ready, later agents x4 | graft | 324 ms ±2% | 874 ms ±8% | 0.37× | beats |
| disk added x4 | graft | 30.2 MiB ±0% | 345.8 MiB ±0% | 0.09× | beats |
| prune x4 | graft | 466 ms ±8% | 644 ms ±6% | 0.72× | beats |
| create x1 | graft-fuse | 48 ms ±28% | 883 ms ±2% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 53 ms ±24% | 884 ms ±2% | 0.06× | beats |
| disk added x1 | graft-fuse | 64.0 KiB ±0% | 85.9 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 57 ms ±17% | 727 ms ±5% | 0.08× | beats |
| create x4 | graft-fuse | 48 ms ±39% | 860 ms ±6% | 0.06× | beats |
| ready, first agent x4 | graft-fuse | 61 ms ±24% | 894 ms ±5% | 0.07× | beats |
| ready, later agents x4 | graft-fuse | 45 ms ±42% | 874 ms ±8% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 345.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 48 ms ±11% | 644 ms ±6% | 0.07× | beats |

Not like-for-like: `graft new` builds the fixture's shared dependency layer, so on these cells the graft's create installs and a `git worktree add` installs nothing. `ready, first agent` measures the same work on both sides and is the value to read.
- small create x1 (graft)
- small create x4 (graft)
- small create x1 (graft-fuse)
- small create x4 (graft-fuse)
