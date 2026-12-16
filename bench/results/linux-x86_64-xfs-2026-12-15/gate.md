# Grafts vs worktrees

Default backend's method: `graft`. It must **beat** `worktree` on every create-matrix value (lower, by more than either side's spread; below the floor of 100 ms or 1 MiB, not higher) and must not lose on any workload inside a workspace. No graft method may **lose** anywhere.

Verdict: **fail**

| method | beats | ties | loses |
| --- | ---: | ---: | ---: |
| graft (default) | 36 | 6 | 3 |
| graft-fuse | 36 | 1 | 8 |

## small

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 504 ms ±8% | 126 ms ±2% | 4.01× | loses ✗ |
| ready, first agent x1 | graft | 664 ms ±10% | 636 ms ±7% | 1.04× | ties ⚠ |
| disk added x1 | graft | 868.0 KiB ±0% | 7.5 MiB ±0% | 0.11× | beats |
| prune x1 | graft | 66 ms ±9% | 76 ms ±34% | 0.86× | beats |
| create x4 | graft | 83 ms ±18% | 114 ms ±5% | 0.73× | beats |
| ready, first agent x4 | graft | 636 ms ±6% | 592 ms ±8% | 1.07× | ties ⚠ |
| ready, later agents x4 | graft | 241 ms ±11% | 623 ms ±11% | 0.39× | beats |
| disk added x4 | graft | 3.0 MiB ±1% | 30.9 MiB ±0% | 0.10× | beats |
| prune x4 | graft | 66 ms ±7% | 83 ms ±29% | 0.79× | beats |
| create x1 | graft-fuse | 573 ms ±11% | 126 ms ±2% | 4.56× | loses ✗ |
| ready, first agent x1 | graft-fuse | 736 ms ±13% | 636 ms ±7% | 1.16× | loses ✗ |
| disk added x1 | graft-fuse | 636.0 KiB ±5% | 7.5 MiB ±0% | 0.08× | beats |
| prune x1 | graft-fuse | 15 ms ±2% | 76 ms ±34% | 0.19× | beats |
| create x4 | graft-fuse | 41 ms ±6% | 114 ms ±5% | 0.36× | beats |
| ready, first agent x4 | graft-fuse | 807 ms ±15% | 592 ms ±8% | 1.36× | loses ✗ |
| ready, later agents x4 | graft-fuse | 222 ms ±3% | 623 ms ±11% | 0.36× | beats |
| disk added x4 | graft-fuse | 786.0 KiB ±0% | 30.9 MiB ±0% | 0.02× | beats |
| prune x4 | graft-fuse | 13 ms ±16% | 83 ms ±29% | 0.15× | beats |

## rust

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 47 ms ±21% | 42 ms ±40% | 1.11× | loses ✗ |
| ready, first agent x1 | graft | 1.72 s ±3% | 1.74 s ±2% | 0.99× | ties ⚠ |
| disk added x1 | graft | 199.7 MiB ±0% | 200.6 MiB ±0% | 1.00× | beats |
| prune x1 | graft | 100 ms ±28% | 109 ms ±27% | 0.92× | ties ⚠ |
| create x4 | graft | 51 ms ±34% | 47 ms ±55% | 1.08× | loses ✗ |
| ready, first agent x4 | graft | 1.74 s ±3% | 1.88 s ±1% | 0.92× | beats |
| ready, later agents x4 | graft | 1.83 s ±2% | 1.81 s ±1% | 1.01× | ties ⚠ |
| disk added x4 | graft | 799.7 MiB ±0% | 803.1 MiB ±0% | 1.00× | beats |
| prune x4 | graft | 108 ms ±7% | 113 ms ±13% | 0.96× | ties ⚠ |
| create x1 | graft-fuse | 38 ms ±44% | 42 ms ±40% | 0.89× | beats |
| ready, first agent x1 | graft-fuse | 3.77 s ±2% | 1.74 s ±2% | 2.17× | loses ✗ |
| disk added x1 | graft-fuse | 203.5 MiB ±0% | 200.6 MiB ±0% | 1.01× | loses ✗ |
| prune x1 | graft-fuse | 107 ms ±12% | 109 ms ±27% | 0.98× | ties ⚠ |
| create x4 | graft-fuse | 35 ms ±37% | 47 ms ±55% | 0.75× | beats |
| ready, first agent x4 | graft-fuse | 3.96 s ±4% | 1.88 s ±1% | 2.11× | loses ✗ |
| ready, later agents x4 | graft-fuse | 4.09 s ±6% | 1.81 s ±1% | 2.26× | loses ✗ |
| disk added x4 | graft-fuse | 807.0 MiB ±0% | 803.1 MiB ±0% | 1.00× | loses ✗ |
| prune x4 | graft-fuse | 92 ms ±6% | 113 ms ±13% | 0.81× | beats |

## tree-10k

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 467 ms ±4% | 776 ms ±1% | 0.60× | beats |
| ready, first agent x1 | graft | 468 ms ±4% | 777 ms ±1% | 0.60× | beats |
| disk added x1 | graft | 5.9 MiB ±0% | 84.9 MiB ±0% | 0.07× | beats |
| prune x1 | graft | 458 ms ±1% | 553 ms ±0% | 0.83× | beats |
| create x4 | graft | 468 ms ±11% | 748 ms ±3% | 0.63× | beats |
| ready, first agent x4 | graft | 464 ms ±13% | 734 ms ±3% | 0.63× | beats |
| ready, later agents x4 | graft | 476 ms ±9% | 748 ms ±3% | 0.64× | beats |
| disk added x4 | graft | 24.6 MiB ±0% | 340.2 MiB ±0% | 0.07× | beats |
| prune x4 | graft | 444 ms ±5% | 528 ms ±1% | 0.84× | beats |
| create x1 | graft-fuse | 45 ms ±12% | 776 ms ±1% | 0.06× | beats |
| ready, first agent x1 | graft-fuse | 47 ms ±6% | 777 ms ±1% | 0.06× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 84.9 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 35 ms ±19% | 553 ms ±0% | 0.06× | beats |
| create x4 | graft-fuse | 39 ms ±5% | 748 ms ±3% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 46 ms ±2% | 734 ms ±3% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 40 ms ±6% | 748 ms ±3% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 340.2 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 32 ms ±1% | 528 ms ±1% | 0.06× | beats |

## mixed

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 466 ms ±1% | 800 ms ±5% | 0.58× | beats |
| ready, first agent x1 | graft | 467 ms ±1% | 801 ms ±5% | 0.58× | beats |
| disk added x1 | graft | 5.9 MiB ±0% | 148.9 MiB ±0% | 0.04× | beats |
| prune x1 | graft | 454 ms ±8% | 541 ms ±2% | 0.84× | beats |
| create x4 | graft | 459 ms ±4% | 799 ms ±0% | 0.57× | beats |
| ready, first agent x4 | graft | 486 ms ±1% | 849 ms ±5% | 0.57× | beats |
| ready, later agents x4 | graft | 445 ms ±2% | 782 ms ±2% | 0.57× | beats |
| disk added x4 | graft | 24.6 MiB ±0% | 596.2 MiB ±0% | 0.04× | beats |
| prune x4 | graft | 445 ms ±7% | 564 ms ±5% | 0.79× | beats |
| create x1 | graft-fuse | 43 ms ±19% | 800 ms ±5% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 47 ms ±24% | 801 ms ±5% | 0.06× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 148.9 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 35 ms ±15% | 541 ms ±2% | 0.06× | beats |
| create x4 | graft-fuse | 39 ms ±23% | 799 ms ±0% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 47 ms ±3% | 849 ms ±5% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 36 ms ±6% | 782 ms ±2% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 596.2 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 33 ms ±15% | 564 ms ±5% | 0.06× | beats |

## deep

| metric | method | graft | worktree | ratio | verdict |
| --- | --- | ---: | ---: | ---: | --- |
| create x1 | graft | 588 ms ±1% | 887 ms ±4% | 0.66× | beats |
| ready, first agent x1 | graft | 590 ms ±1% | 889 ms ±4% | 0.66× | beats |
| disk added x1 | graft | 7.5 MiB ±0% | 86.4 MiB ±0% | 0.09× | beats |
| prune x1 | graft | 455 ms ±3% | 705 ms ±9% | 0.65× | beats |
| create x4 | graft | 573 ms ±2% | 857 ms ±1% | 0.67× | beats |
| ready, first agent x4 | graft | 593 ms ±1% | 886 ms ±2% | 0.67× | beats |
| ready, later agents x4 | graft | 574 ms ±2% | 847 ms ±1% | 0.68× | beats |
| disk added x4 | graft | 30.8 MiB ±0% | 346.4 MiB ±0% | 0.09× | beats |
| prune x4 | graft | 440 ms ±1% | 632 ms ±13% | 0.70× | beats |
| create x1 | graft-fuse | 47 ms ±11% | 887 ms ±4% | 0.05× | beats |
| ready, first agent x1 | graft-fuse | 48 ms ±11% | 889 ms ±4% | 0.05× | beats |
| disk added x1 | graft-fuse | 60.0 KiB ±0% | 86.4 MiB ±0% | 0.00× | beats |
| prune x1 | graft-fuse | 34 ms ±8% | 705 ms ±9% | 0.05× | beats |
| create x4 | graft-fuse | 43 ms ±0% | 857 ms ±1% | 0.05× | beats |
| ready, first agent x4 | graft-fuse | 51 ms ±25% | 886 ms ±2% | 0.06× | beats |
| ready, later agents x4 | graft-fuse | 46 ms ±12% | 847 ms ±1% | 0.05× | beats |
| disk added x4 | graft-fuse | 178.0 KiB ±0% | 346.4 MiB ±0% | 0.00× | beats |
| prune x4 | graft-fuse | 34 ms ±11% | 632 ms ±13% | 0.05× | beats |
