# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 5 | 5 | 8 |
| graft-fuse | 3 | 1 | 14 |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| cargo-build-cold | graft | 441 ms ±5% | 425 ms ±6% | 1.04× | ties ⚠ |
| cargo-build-cold | graft-fuse | 1.36 s ±8% | 425 ms ±6% | 3.19× | loses ✗ |
| cargo-test | graft | 798 ms ±8% | 655 ms ±4% | 1.22× | loses ✗ |
| cargo-test | graft-fuse | 1.03 s ±22% | 655 ms ±4% | 1.57× | loses ✗ |
| find | graft | 11 ms ±32% | 4 ms ±7% | 2.42× | loses ✗ |
| find | graft-fuse | 17 ms ±7% | 4 ms ±7% | 3.78× | loses ✗ |
| git-commit | graft | 22 ms ±76% | 19 ms ±24% | 1.15× | loses ✗ |
| git-commit | graft-fuse | 37 ms ±2% | 19 ms ±24% | 2.00× | loses ✗ |
| git-diff | graft | 19 ms ±30% | 10 ms ±32% | 1.99× | loses ✗ |
| git-diff | graft-fuse | 20 ms ±40% | 10 ms ±32% | 2.06× | loses ✗ |
| git-status | graft | 19 ms ±34% | 12 ms ±22% | 1.51× | loses ✗ |
| git-status | graft-fuse | 40 ms ±30% | 12 ms ±22% | 3.20× | loses ✗ |
| ls-R | graft | 22 ms ±21% | 11 ms ±4% | 2.01× | loses ✗ |
| ls-R | graft-fuse | 50 ms ±1% | 11 ms ±4% | 4.66× | loses ✗ |
| rg | graft | 8 ms ±34% | 7 ms ±24% | 1.07× | loses ✗ |
| rg | graft-fuse | 16 ms ±3% | 7 ms ±24% | 2.17× | loses ✗ |
| write-10k-small | graft | 245 ms ±9% | 242 ms ±6% | 1.01× | ties ⚠ |
| write-10k-small | graft-fuse | 16.31 s ±45% | 242 ms ±6% | 67.43× | loses ✗ |
| write-1gib | graft | 3.67 s ±283% | 1.49 s ±51% | 2.46× | ties ⚠ |
| write-1gib | graft-fuse | 3.43 s ±140% | 1.49 s ±51% | 2.30× | ties ⚠ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| find | graft | 6 ms ±31% | 6 ms ±8% | 0.98× | beats |
| find | graft-fuse | 17 ms ±2% | 6 ms ±8% | 2.81× | loses ✗ |
| git-commit | graft | 56 ms ±19% | 55 ms ±29% | 1.01× | loses ✗ |
| git-commit | graft-fuse | 54 ms ±45% | 55 ms ±29% | 0.99× | beats |
| git-diff | graft | 29 ms ±22% | 40 ms ±14% | 0.72× | beats |
| git-diff | graft-fuse | 25 ms ±7% | 40 ms ±14% | 0.64× | beats |
| git-status | graft | 32 ms ±8% | 42 ms ±15% | 0.76× | beats |
| git-status | graft-fuse | 42 ms ±26% | 42 ms ±15% | 0.99× | beats |
| ls-R | graft | 59 ms ±1% | 60 ms ±5% | 0.98× | beats |
| ls-R | graft-fuse | 367 ms ±7% | 60 ms ±5% | 6.09× | loses ✗ |
| rg | graft | 34 ms ±6% | 36 ms ±3% | 0.94× | beats |
| rg | graft-fuse | 185 ms ±27% | 36 ms ±3% | 5.19× | loses ✗ |
| write-10k-small | graft | 264 ms ±32% | 258 ms ±22% | 1.02× | ties ⚠ |
| write-10k-small | graft-fuse | 17.21 s ±14% | 258 ms ±22% | 66.76× | loses ✗ |
| write-1gib | graft | 1.94 s ±11% | 2.02 s ±26% | 0.96× | ties ⚠ |
| write-1gib | graft-fuse | 3.64 s ±14% | 2.02 s ±26% | 1.80× | loses ✗ |
