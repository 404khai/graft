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
| load average at start | 2.07, 2.45, 2.67 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /home/user/.capy/work/bench-fs/mnt/xfs/l-linux-x86_64-xfs-2026-12-16-materialize --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16-materialize --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures small,rust,tree-10k --runs 3` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 183 ms ±35% ⚠ | 239 ms ±24% ⚠ | 260 ms ±22% ⚠ |
| merge-to-main | 1.65 s ±8% | 397 ms ±29% ⚠ | 507 ms ±23% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 163 ms ±16% ⚠ | 152 ms ±55% ⚠ | 144 ms ±17% ⚠ |
| merge-to-main | 4.51 s ±5% | 3.10 s ±3% | 2.95 s ±3% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 373 ms ±47% ⚠ | 319 ms ±131% ⚠ | 560 ms ±94% ⚠ |
| merge-to-main | 3.74 s ±19% ⚠ | 520 ms ±13% ⚠ | 273 ms ±61% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `b28b1601475dbbda71ce13775f2f7f680d772eed`
- small merge-to-main: every method produced tree `b28b1601475dbbda71ce13775f2f7f680d772eed`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
