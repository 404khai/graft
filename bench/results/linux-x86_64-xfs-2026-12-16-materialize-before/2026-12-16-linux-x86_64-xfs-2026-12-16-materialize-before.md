# Graft vs git worktrees: linux-x86_64-xfs-2026-12-16-materialize-before, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-before.json`](2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-before.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| load average at start | 1.93, 2.52, 2.72 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /home/user/.capy/work/target-before/release/graft --work /home/user/.capy/work/bench-fs/mnt/xfs/l-linux-x86_64-xfs-2026-12-16-materialize-before --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16-materialize-before --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures small,rust,tree-10k --runs 3` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 515 ms ±30% ⚠ | 184 ms ±10% ⚠ | 181 ms ±18% ⚠ |
| merge-to-main | 1.37 s ±11% ⚠ | 326 ms ±11% ⚠ | 325 ms ±13% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 251 ms ±9% | 146 ms ±10% ⚠ | 134 ms ±21% ⚠ |
| merge-to-main | 3.30 s ±11% ⚠ | 2.99 s ±8% | 3.09 s ±9% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 2.72 s ±25% ⚠ | 722 ms ±51% ⚠ | 703 ms ±74% ⚠ |
| merge-to-main | 3.63 s ±22% ⚠ | 271 ms ±96% ⚠ | 421 ms ±95% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `1248a432e3589afe637199d570419b6208e22b67`
- small merge-to-main: every method produced tree `1248a432e3589afe637199d570419b6208e22b67`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
