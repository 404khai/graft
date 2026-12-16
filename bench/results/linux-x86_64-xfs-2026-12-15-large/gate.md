# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **pass**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 4 | 0 | 0 |
| graft-fuse | 4 | 0 | 0 |

## tree-100k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 4.20 s ±2% | 7.24 s ±2% | 0.58× | beats |
| ready, first agent x1 | graft | 4.21 s ±2% | 7.24 s ±2% | 0.58× | beats |
| disk added x1 | graft | 61.5 MiB ±0% | 850.6 MiB ±0% | 0.07× | beats |
| prune x1 | graft | 4.34 s ±0% | 5.28 s ±2% | 0.82× | beats |
| create x1 | graft-fuse | 53 ms ±2% | 7.24 s ±2% | 0.01× | beats |
| ready, first agent x1 | graft-fuse | 57 ms ±7% | 7.24 s ±2% | 0.01× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 850.6 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 284 ms ±10% | 5.28 s ±2% | 0.05× | beats |
