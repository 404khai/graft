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
| load average at start | 3.08, 2.58, 2.43 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures tree-10k,small,rust` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 397 ms ±15% ⚠ | 155 ms ±17% ⚠ | 158 ms ±52% ⚠ |
| merge-to-main | 696 ms ±3% | 277 ms ±10% ⚠ | 278 ms ±34% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 195 ms ±7% | 95 ms ±38% | 94 ms ±41% |
| merge-to-main | 2.09 s ±6% | 1.86 s ±2% | 1.84 s ±7% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.78 s ±7% | 530 ms ±29% ⚠ | 488 ms ±54% ⚠ |
| merge-to-main | 1.52 s ±9% | 438 ms ±4% | 267 ms ±94% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `ceed0fc67e0afd0481685205e1828efca393a7f6`
- small merge-to-main: every method produced tree `ceed0fc67e0afd0481685205e1828efca393a7f6`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
