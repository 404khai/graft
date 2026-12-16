# Graft vs git worktrees: linux-x86_64-xfs-2026-12-16-landing-interleaved, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-xfs-2026-12-16-landing-interleaved.json`](2026-12-16-linux-x86_64-xfs-2026-12-16-landing-interleaved.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Landing path

### # Graft benchmark: the landing path

| | |
| --- | --- |
| machine | 4 vCPU cloud, XFS loop volume (reflink=1), 2026-12-16 |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.91, 1.91, 1.60 |
| command | `./target/release/graft-bench landing --graft ./target/release/graft --work /mnt/graft-bench/mnt/xfs/bench --out bench/results/linux-x86_64-xfs-2026-12-16-landing-interleaved --fixtures small,rust,tree-10k --methods graft,worktree --runs 3 --machine 4 vCPU cloud, XFS loop volume (reflink=1), 2026-12-16` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree |
| --- | ---: | ---: |
| land-branch-push | 111 ms ±28% ⚠ | 175 ms ±53% ⚠ |
| merge-to-main | 923 ms ±4% | 347 ms ±15% ⚠ |

## rust

| operation | graft | worktree |
| --- | ---: | ---: |
| land-branch-push | 102 ms ±49% ⚠ | 156 ms ±6% |
| merge-to-main | 2.21 s ±11% ⚠ | 1.83 s ±2% |

## tree-10k

| operation | graft | worktree |
| --- | ---: | ---: |
| land-branch-push | 272 ms ±31% ⚠ | 552 ms ±17% ⚠ |
| merge-to-main | 1.17 s ±17% ⚠ | 411 ms ±1% |

## Same change, same content

- small land-branch-push: every method produced tree `44fa03d75ef2fb533be4f405e8c92e4abbdb791d`
- small merge-to-main: every method produced tree `44fa03d75ef2fb533be4f405e8c92e4abbdb791d`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
