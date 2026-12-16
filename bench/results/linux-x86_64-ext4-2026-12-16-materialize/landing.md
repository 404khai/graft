# Graft benchmark: the landing path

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
| load average at start | 1.73, 2.43, 2.64 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /home/user/.capy/work/bench-fs/mnt/ext4/l-linux-x86_64-ext4-2026-12-16-materialize --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16-materialize --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback) --fixtures small,rust,tree-10k --runs 3` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 116 ms ±13% ⚠ | 164 ms ±18% ⚠ | 166 ms ±10% ⚠ |
| merge-to-main | 1.23 s ±2% | 305 ms ±4% | 317 ms ±9% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 113 ms ±8% | 123 ms ±10% ⚠ | 128 ms ±8% |
| merge-to-main | 3.74 s ±19% ⚠ | 2.50 s ±4% | 2.64 s ±4% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 248 ms ±9% | 643 ms ±31% ⚠ | 548 ms ±29% ⚠ |
| merge-to-main | 2.58 s ±43% ⚠ | 315 ms ±14% ⚠ | 250 ms ±30% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `d2c6888beeeba6471b75172ff41e005c6b7c9b8c`
- small merge-to-main: every method produced tree `d2c6888beeeba6471b75172ff41e005c6b7c9b8c`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
