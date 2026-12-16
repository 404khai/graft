# Graft benchmark: the landing path

| | |
| --- | --- |
| machine | 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.3.0 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.66, 1.71, 1.85 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine 4 vCPU cloud, ext4 loop volume (no reflinks: copy fallback), main 3be53fc` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 133 ms ±51% ⚠ | 217 ms ±20% ⚠ | 189 ms ±13% ⚠ |
| merge-to-main | 835 ms ±24% ⚠ | 293 ms ±20% ⚠ | 312 ms ±14% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 84 ms ±49% | 154 ms ±53% ⚠ | 124 ms ±63% ⚠ |
| merge-to-main | 2.24 s ±160% ⚠ | 1.84 s ±6% | 1.94 s ±3% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 185 ms ±10% ⚠ | 534 ms ±32% ⚠ | 509 ms ±23% ⚠ |
| merge-to-main | 1.04 s ±27% ⚠ | 211 ms ±100% ⚠ | 389 ms ±6% |

## Same change, same content

- small land-branch-push: every method produced tree `41c559b8ab1fccac20a19e8cfdf73edb6b179faf`
- small merge-to-main: every method produced tree `41c559b8ab1fccac20a19e8cfdf73edb6b179faf`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
