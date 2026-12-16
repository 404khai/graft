# Graft vs git worktrees: linux-x86_64-ext4-2026-12-16-materialize-tree10k, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-ext4-2026-12-16-materialize-tree10k.json`](2026-12-16-linux-x86_64-ext4-2026-12-16-materialize-tree10k.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| runs | 7 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.19, 1.65, 2.18 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /home/user/.capy/work/bench-fs/mnt/ext4/t-linux-x86_64-ext4-2026-12-16-materialize-tree10k --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16-materialize-tree10k --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures tree-10k --runs 7` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 187 ms ±30% ⚠ | 536 ms ±86% ⚠ | 496 ms ±99% ⚠ |
| merge-to-main | 2.30 s ±42% ⚠ | 306 ms ±87% ⚠ | 324 ms ±78% ⚠ |

## Same change, same content

- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
