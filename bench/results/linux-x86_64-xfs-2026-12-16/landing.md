# Graft benchmark: the landing path

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.94, 1.86, 1.92 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 100 ms ±66% | 153 ms ±42% ⚠ | 173 ms ±27% ⚠ |
| merge-to-main | 768 ms ±25% ⚠ | 254 ms ±37% ⚠ | 301 ms ±27% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 95 ms ±68% | 127 ms ±32% ⚠ | 93 ms ±48% |
| merge-to-main | 2.23 s ±10% ⚠ | 1.88 s ±9% | 1.91 s ±4% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 277 ms ±22% ⚠ | 505 ms ±17% ⚠ | 237 ms ±175% ⚠ |
| merge-to-main | 1.29 s ±23% ⚠ | 360 ms ±16% ⚠ | 272 ms ±75% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `8dde2ca27fc986aa78f3d5570cc37d2ba1759812`
- small merge-to-main: every method produced tree `8dde2ca27fc986aa78f3d5570cc37d2ba1759812`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
