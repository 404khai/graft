# Graft benchmark: the landing path

| | |
| --- | --- |
| machine | 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.76, 1.69, 1.86 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine 4 vCPU cloud, XFS loop volume (reflink=1), main 3be53fc --fixtures small,rust,tree-10k` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 100 ms ±64% | 183 ms ±39% ⚠ | 187 ms ±36% ⚠ |
| merge-to-main | 669 ms ±23% ⚠ | 290 ms ±19% ⚠ | 336 ms ±26% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 89 ms ±38% | 98 ms ±10% | 92 ms ±39% |
| merge-to-main | 2.20 s ±6% | 1.97 s ±5% | 1.83 s ±10% ⚠ |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 193 ms ±33% ⚠ | 493 ms ±7% | 432 ms ±99% ⚠ |
| merge-to-main | 1.12 s ±19% ⚠ | 266 ms ±101% ⚠ | 246 ms ±118% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `8dde2ca27fc986aa78f3d5570cc37d2ba1759812`
- small merge-to-main: every method produced tree `8dde2ca27fc986aa78f3d5570cc37d2ba1759812`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
