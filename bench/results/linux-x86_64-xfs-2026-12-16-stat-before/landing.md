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
| load average at start | 3.40, 3.11, 1.84 |
| command | `./target/release/graft-bench landing --graft /tmp/graft-base-bin --work /mnt/graft-bench/mnt/xfs/bench --out bench/results/tmp-stat-before --fixtures tree-10k,small,rust --runs 3 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 178 ms ±17% ⚠ | 189 ms ±26% ⚠ | 207 ms ±20% ⚠ |
| merge-to-main | 1.24 s ±26% ⚠ | 348 ms ±12% ⚠ | 337 ms ±7% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 126 ms ±4% | 172 ms ±34% ⚠ | 133 ms ±30% ⚠ |
| merge-to-main | 3.19 s ±6% | 3.21 s ±14% ⚠ | 2.98 s ±7% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 422 ms ±88% ⚠ | 703 ms ±39% ⚠ | 543 ms ±35% ⚠ |
| merge-to-main | 2.94 s ±19% ⚠ | 472 ms ±13% ⚠ | 527 ms ±73% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `6386326bbaebe15f53ab137a297c45f529fd63e0`
- small merge-to-main: every method produced tree `6386326bbaebe15f53ab137a297c45f529fd63e0`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
