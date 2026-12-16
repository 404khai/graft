# Graft vs git worktrees: ext4-integrate-before, 2026-12-16

Machine-readable data: [`2026-12-16-ext4-integrate-before.json`](2026-12-16-ext4-integrate-before.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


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
| load average at start | 2.20, 1.54, 0.69 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/ext4-integrate-before --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures tree-10k,small,rust` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 444 ms ±10% ⚠ | 139 ms ±51% ⚠ | 144 ms ±28% ⚠ |
| merge-to-main | 1.14 s ±14% ⚠ | 235 ms ±34% ⚠ | 267 ms ±5% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 217 ms ±65% ⚠ | 114 ms ±17% ⚠ | 142 ms ±17% ⚠ |
| merge-to-main | 2.50 s ±10% | 1.91 s ±5% | 1.86 s ±8% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.51 s ±22% ⚠ | 478 ms ±11% ⚠ | 527 ms ±16% ⚠ |
| merge-to-main | 2.17 s ±19% ⚠ | 388 ms ±62% ⚠ | 342 ms ±16% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `5425280c98b738a51bb8956e1b3121c915d51806`
- small merge-to-main: every method produced tree `5425280c98b738a51bb8956e1b3121c915d51806`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
