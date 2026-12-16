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
| load average at start | 2.63, 2.89, 1.93 |
| command | `./target/release/graft-bench landing --graft target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out bench/results/tmp-stat-after --fixtures tree-10k,small,rust --runs 3 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 152 ms ±8% | 232 ms ±22% ⚠ | 209 ms ±25% ⚠ |
| merge-to-main | 1.15 s ±16% ⚠ | 380 ms ±21% ⚠ | 406 ms ±9% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 163 ms ±39% ⚠ | 124 ms ±26% ⚠ | 140 ms ±17% ⚠ |
| merge-to-main | 3.51 s ±7% | 3.07 s ±17% ⚠ | 3.08 s ±10% ⚠ |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 424 ms ±71% ⚠ | 624 ms ±55% ⚠ | 468 ms ±66% ⚠ |
| merge-to-main | 1.87 s ±26% ⚠ | 324 ms ±17% ⚠ | 453 ms ±47% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `6386326bbaebe15f53ab137a297c45f529fd63e0`
- small merge-to-main: every method produced tree `6386326bbaebe15f53ab137a297c45f529fd63e0`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
