# Graft vs git worktrees: linux-x86_64-xfs-2026-12-16-materialize-tree10k-before, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-tree10k-before.json`](2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-tree10k-before.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| runs | 7 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.66, 2.20, 2.52 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /home/user/.capy/work/target-before/release/graft --work /home/user/.capy/work/bench-fs/mnt/xfs/t-linux-x86_64-xfs-2026-12-16-materialize-tree10k-before --out /workspace/graft/bench/results/linux-x86_64-xfs-2026-12-16-materialize-tree10k-before --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported) --fixtures tree-10k --runs 7` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 2.34 s ±58% ⚠ | 632 ms ±71% ⚠ | 297 ms ±129% ⚠ |
| merge-to-main | 3.35 s ±12% ⚠ | 320 ms ±71% ⚠ | 359 ms ±26% ⚠ |

## Same change, same content

- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
