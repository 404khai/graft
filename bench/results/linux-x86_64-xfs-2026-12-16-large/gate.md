# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Run: 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc.

Verdict: **pass**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 4 | 0 | 0 |
| graft-fuse | 4 | 0 | 0 |

## tree-100k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 2.37 s ±3% | 7.36 s ±1% | 0.32× | beats |
| ready, first agent x1 | graft | 2.37 s ±3% | 7.36 s ±1% | 0.32× | beats |
| disk added x1 | graft | 61.6 MiB ±0% | 850.7 MiB ±0% | 0.07× | beats |
| prune x1 | graft | 4.70 s ±8% | 5.37 s ±1% | 0.88× | beats |
| create x1 | graft-fuse | 50 ms ±33% | 7.36 s ±1% | 0.01× | beats |
| ready, first agent x1 | graft-fuse | 55 ms ±22% | 7.36 s ±1% | 0.01× | beats |
| disk added x1 | graft-fuse | 64.0 KiB ±0% | 850.7 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 317 ms ±6% | 5.37 s ±1% | 0.06× | beats |
