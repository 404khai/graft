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
| load average at start | 1.97, 1.87, 1.86 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-16 --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 101 ms ±54% ⚠ | 172 ms ±36% ⚠ | 156 ms ±41% ⚠ |
| merge-to-main | 929 ms ±25% ⚠ | 293 ms ±26% ⚠ | 247 ms ±34% ⚠ |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 122 ms ±47% ⚠ | 138 ms ±26% ⚠ | 115 ms ±36% ⚠ |
| merge-to-main | 2.16 s ±9% | 1.94 s ±6% | 1.90 s ±3% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |
| land-branch-push | 169 ms ±4% | 477 ms ±24% ⚠ | 459 ms ±54% ⚠ |
| merge-to-main | 992 ms ±37% ⚠ | 375 ms ±64% ⚠ | 446 ms ±52% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `41c559b8ab1fccac20a19e8cfdf73edb6b179faf`
- small merge-to-main: every method produced tree `41c559b8ab1fccac20a19e8cfdf73edb6b179faf`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
