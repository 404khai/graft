# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 4 | 6 | 8 |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| cargo-build-cold | graft | 461 ms ±4% | 455 ms ±6% | 1.01× | ties ⚠ |
| cargo-test | graft | 872 ms ±9% | 900 ms ±13% | 0.97× | ties ⚠ |
| find | graft | 8 ms ±7% | 8 ms ±1% | 1.04× | loses ✗ |
| git-commit | graft | 35 ms ±32% | 32 ms ±22% | 1.09× | loses ✗ |
| git-diff | graft | 21 ms ±11% | 20 ms ±13% | 1.09× | loses ✗ |
| git-status | graft | 21 ms ±38% | 24 ms ±10% | 0.88× | beats |
| ls-R | graft | 16 ms ±44% | 26 ms ±14% | 0.62× | beats |
| rg | graft | 8 ms ±3% | 10 ms ±14% | 0.81× | beats |
| write-10k-small | graft | 240 ms ±3% | 241 ms ±14% | 1.00× | ties ⚠ |
| write-1gib | graft | 4.67 s ±84% | 2.63 s ±62% | 1.77× | ties ⚠ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| find | graft | 8 ms ±6% | 8 ms ±7% | 1.04× | loses ✗ |
| git-commit | graft | 72 ms ±7% | 66 ms ±6% | 1.09× | loses ✗ |
| git-diff | graft | 39 ms ±20% | 38 ms ±21% | 1.03× | loses ✗ |
| git-status | graft | 54 ms ±13% | 49 ms ±60% | 1.11× | loses ✗ |
| ls-R | graft | 61 ms ±4% | 61 ms ±50% | 0.99× | beats |
| rg | graft | 35 ms ±19% | 34 ms ±23% | 1.06× | loses ✗ |
| write-10k-small | graft | 241 ms ±20% | 233 ms ±2% | 1.03× | ties ⚠ |
| write-1gib | graft | 2.67 s ±24% | 2.83 s ±23% | 0.94× | ties ⚠ |
