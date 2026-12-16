# Graft vs git worktrees: xfs-integrate-before, 2026-12-16

Machine-readable data: [`2026-12-16-xfs-integrate-before.json`](2026-12-16-xfs-integrate-before.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Landing path

### # Graft benchmark: the landing path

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
| load average at start | 2.90, 1.35, 0.52 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/xfs/bench/bench --out /workspace/graft/bench/results/xfs-integrate-before --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures tree-10k,small,rust` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 491 ms ±31% ⚠ | 182 ms ±21% ⚠ | 184 ms ±30% ⚠ |
| merge-to-main | 1.36 s ±24% ⚠ | 305 ms ±23% ⚠ | 334 ms ±12% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 294 ms ±26% ⚠ | 126 ms ±24% ⚠ | 122 ms ±41% ⚠ |
| merge-to-main | 2.67 s ±21% ⚠ | 1.89 s ±4% | 1.86 s ±7% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.72 s ±50% ⚠ | 645 ms ±52% ⚠ | 448 ms ±56% ⚠ |
| merge-to-main | 2.78 s ±23% ⚠ | 434 ms ±7% | 345 ms ±54% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `ceed0fc67e0afd0481685205e1828efca393a7f6`
- small merge-to-main: every method produced tree `ceed0fc67e0afd0481685205e1828efca393a7f6`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
