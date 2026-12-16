# Graft vs git worktrees: linux-x86_64-ext4-2026-12-16-materialize-before, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-ext4-2026-12-16-materialize-before.json`](2026-12-16-linux-x86_64-ext4-2026-12-16-materialize-before.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Landing path

### # Graft benchmark: the landing path

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 2.97, 2.75, 2.75 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /home/user/.capy/work/target-before/release/graft --work /home/user/.capy/work/bench-fs/mnt/ext4/l-linux-x86_64-ext4-2026-12-16-materialize-before --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16-materialize-before --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures small,rust,tree-10k --runs 3` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 446 ms ±17% ⚠ | 195 ms ±47% ⚠ | 177 ms ±30% ⚠ |
| merge-to-main | 1.40 s ±7% | 405 ms ±19% ⚠ | 341 ms ±2% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 297 ms ±16% ⚠ | 119 ms ±18% ⚠ | 144 ms ±24% ⚠ |
| merge-to-main | 3.90 s ±11% ⚠ | 2.77 s ±7% | 2.67 s ±8% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.86 s ±43% ⚠ | 381 ms ±69% ⚠ | 445 ms ±43% ⚠ |
| merge-to-main | 2.73 s ±20% ⚠ | 465 ms ±68% ⚠ | 439 ms ±60% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `af3e9dbbccb7d5aa2e9ef0d13f1293290556053c`
- small merge-to-main: every method produced tree `af3e9dbbccb7d5aa2e9ef0d13f1293290556053c`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
