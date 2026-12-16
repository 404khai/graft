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
| load average at start | 2.24, 2.04, 2.18 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-15-landing --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 403 ms ±36% ⚠ | 152 ms ±7% | 149 ms ±16% ⚠ |
| merge-to-main | 1.13 s ±28% ⚠ | 225 ms ±6% | 228 ms ±12% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 223 ms ±17% ⚠ | 91 ms ±11% | 86 ms ±36% |
| merge-to-main | 2.39 s ±4% | 1.75 s ±6% | 1.78 s ±3% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.89 s ±13% ⚠ | 438 ms ±79% ⚠ | 476 ms ±91% ⚠ |
| merge-to-main | 2.50 s ±16% ⚠ | 196 ms ±98% ⚠ | 258 ms ±77% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `57f1bd515f0ff1cbb2610dce156aca54b7a6d0be`
- small merge-to-main: every method produced tree `57f1bd515f0ff1cbb2610dce156aca54b7a6d0be`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
