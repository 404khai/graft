# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 17 | 7 | 12 |
| graft-fuse | 26 | 3 | 7 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 532 ms ±12% | 130 ms ±5% | 4.08× | loses ✗ |
| ready, first agent x1 | graft | 692 ms ±9% | 673 ms ±4% | 1.03× | ties ⚠ |
| disk added x1 | graft | 7.7 MiB ±0% | 7.3 MiB ±0% | 1.06× | loses ✗ |
| prune x1 | graft | 62 ms ±51% | 85 ms ±3% | 0.72× | beats |
| create x4 | graft | 64 ms ±11% | 112 ms ±26% | 0.57× | beats |
| ready, first agent x4 | graft | 696 ms ±1% | 690 ms ±13% | 1.01× | ties ⚠ |
| ready, later agents x4 | graft | 214 ms ±7% | 655 ms ±12% | 0.33× | beats |
| disk added x4 | graft | 29.6 MiB ±0% | 29.1 MiB ±0% | 1.02× | loses ✗ |
| prune x4 | graft | 53 ms ±21% | 52 ms ±15% | 1.01× | loses ✗ |
| create x1 | graft-fuse | 578 ms ±10% | 130 ms ±5% | 4.43× | loses ✗ |
| ready, first agent x1 | graft-fuse | 762 ms ±10% | 673 ms ±4% | 1.13× | loses ✗ |
| disk added x1 | graft-fuse | 520.0 KiB ±0% | 7.3 MiB ±0% | 0.07× | beats |
| prune x1 | graft-fuse | 17 ms ±18% | 85 ms ±3% | 0.20× | beats |
| create x4 | graft-fuse | 40 ms ±12% | 112 ms ±26% | 0.36× | beats |
| ready, first agent x4 | graft-fuse | 778 ms ±2% | 690 ms ±13% | 1.13× | loses ✗ |
| ready, later agents x4 | graft-fuse | 228 ms ±10% | 655 ms ±12% | 0.35× | beats |
| disk added x4 | graft-fuse | 668.0 KiB ±0% | 29.1 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 12 ms ±26% | 52 ms ±15% | 0.23× | beats |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 43 ms ±5% | 54 ms ±10% | 0.80× | beats |
| ready, first agent x1 | graft | 1.76 s ±6% | 1.79 s ±5% | 0.98× | ties ⚠ |
| disk added x1 | graft | 201.0 MiB ±0% | 200.9 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 110 ms ±25% | 135 ms ±3% | 0.81× | ties ⚠ |
| create x4 | graft | 55 ms ±5% | 43 ms ±37% | 1.27× | loses ✗ |
| ready, first agent x4 | graft | 1.81 s ±5% | 1.84 s ±0% | 0.98× | ties ⚠ |
| ready, later agents x4 | graft | 1.84 s ±3% | 1.75 s ±0% | 1.05× | loses ✗ |
| disk added x4 | graft | 804.1 MiB ±0% | 803.6 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 107 ms ±26% | 125 ms ±2% | 0.85× | ties ⚠ |
| create x1 | graft-fuse | 40 ms ±31% | 54 ms ±10% | 0.74× | beats |
| ready, first agent x1 | graft-fuse | 3.62 s ±2% | 1.79 s ±5% | 2.02× | loses ✗ |
| disk added x1 | graft-fuse | 203.4 MiB ±0% | 200.9 MiB ±0% | 1.01× | loses ✗ |
| prune x1 | graft-fuse | 134 ms ±17% | 135 ms ±3% | 0.99× | ties ⚠ |
| create x4 | graft-fuse | 41 ms ±0% | 43 ms ±37% | 0.95× | beats |
| ready, first agent x4 | graft-fuse | 3.49 s ±2% | 1.84 s ±0% | 1.90× | loses ✗ |
| ready, later agents x4 | graft-fuse | 3.63 s ±4% | 1.75 s ±0% | 2.08× | loses ✗ |
| disk added x4 | graft-fuse | 806.7 MiB ±1% | 803.6 MiB ±0% | 1.00× | ties ⚠ |
| prune x4 | graft-fuse | 129 ms ±15% | 125 ms ±2% | 1.03× | ties ⚠ |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 294 ms ±1% | 772 ms ±2% | 0.38× | beats |
| ready, first agent x1 | graft | 295 ms ±1% | 774 ms ±2% | 0.38× | beats |
| disk added x1 | graft | 80.2 MiB ±0% | 80.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 346 ms ±4% | 364 ms ±3% | 0.95× | beats |
| create x4 | graft | 258 ms ±0% | 762 ms ±9% | 0.34× | beats |
| ready, first agent x4 | graft | 300 ms ±4% | 756 ms ±11% | 0.40× | beats |
| ready, later agents x4 | graft | 254 ms ±1% | 772 ms ±10% | 0.33× | beats |
| disk added x4 | graft | 320.9 MiB ±0% | 320.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 316 ms ±11% | 347 ms ±5% | 0.91× | ties ⚠ |
| create x1 | graft-fuse | 40 ms ±25% | 772 ms ±2% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 42 ms ±24% | 774 ms ±2% | 0.05× | beats |
| disk added x1 | graft-fuse | 76.0 KiB ±0% | 80.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 34 ms ±13% | 364 ms ±3% | 0.09× | beats |
| create x4 | graft-fuse | 41 ms ±18% | 762 ms ±9% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 48 ms ±18% | 756 ms ±11% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 41 ms ±25% | 772 ms ±10% | 0.05× | beats |
| disk added x4 | graft-fuse | 192.0 KiB ±0% | 320.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 36 ms ±7% | 347 ms ±5% | 0.10× | beats |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 301 ms ±5% | 861 ms ±5% | 0.35× | beats |
| ready, first agent x1 | graft | 302 ms ±5% | 862 ms ±5% | 0.35× | beats |
| disk added x1 | graft | 144.2 MiB ±0% | 144.2 MiB ±0% | 1.00× | loses ✗ |
| prune x1 | graft | 348 ms ±0% | 364 ms ±3% | 0.96× | beats |
| create x4 | graft | 297 ms ±10% | 861 ms ±1% | 0.34× | beats |
| ready, first agent x4 | graft | 305 ms ±5% | 885 ms ±9% | 0.34× | beats |
| ready, later agents x4 | graft | 290 ms ±11% | 853 ms ±2% | 0.34× | beats |
| disk added x4 | graft | 576.9 MiB ±0% | 576.8 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft | 326 ms ±5% | 359 ms ±3% | 0.91× | beats |
| create x1 | graft-fuse | 48 ms ±26% | 861 ms ±5% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 51 ms ±23% | 862 ms ±5% | 0.06× | beats |
| disk added x1 | graft-fuse | 76.0 KiB ±0% | 144.2 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 36 ms ±15% | 364 ms ±3% | 0.10× | beats |
| create x4 | graft-fuse | 46 ms ±22% | 861 ms ±1% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 54 ms ±21% | 885 ms ±9% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 47 ms ±24% | 853 ms ±2% | 0.05× | beats |
| disk added x4 | graft-fuse | 192.0 KiB ±0% | 576.8 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 35 ms ±2% | 359 ms ±3% | 0.10× | beats |
