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
| load average at start | 1.91, 2.02, 2.16 |
| command | `/workspace/graft/target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /mnt/graft-bench/mnt/ext4/bench --out /workspace/graft/bench/results/linux-x86_64-ext4-2026-12-15-landing --machine cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback)` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 394 ms ±20% ⚠ | 148 ms ±76% ⚠ | 159 ms ±33% ⚠ |
| merge-to-main | 1.24 s ±33% ⚠ | 300 ms ±35% ⚠ | 226 ms ±9% |

## rust

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 177 ms ±88% ⚠ | 85 ms ±84% | 81 ms ±25% |
| merge-to-main | 2.48 s ±10% | 1.83 s ±14% ⚠ | 1.83 s ±9% |

## tree-10k

| operation | graft | worktree | clone-shared |
| --- | ---: | ---: | ---: |\n| land-branch-push | 1.41 s ±3% | 467 ms ±15% ⚠ | 430 ms ±88% ⚠ |
| merge-to-main | 2.00 s ±17% ⚠ | 311 ms ±44% ⚠ | 311 ms ±47% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `ab4adab945afe5d27756fa561c56674de1cb5d0a`
- small merge-to-main: every method produced tree `ab4adab945afe5d27756fa561c56674de1cb5d0a`
- rust land-branch-push: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- rust merge-to-main: every method produced tree `772cefa217c1635da40314258739831d20c8429a`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
