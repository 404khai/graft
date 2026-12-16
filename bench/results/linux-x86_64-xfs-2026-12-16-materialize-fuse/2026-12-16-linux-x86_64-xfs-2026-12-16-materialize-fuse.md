# Graft vs git worktrees: linux-x86_64-xfs-2026-12-16-materialize-fuse, 2026-12-16

Machine-readable data: [`2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-fuse.json`](2026-12-16-linux-x86_64-xfs-2026-12-16-materialize-fuse.json). Raw rows: `results.csv` (create matrix), `workloads.csv` (inside a workspace), `landing.csv` (landing path). Method: [`bench/README.md`](../../README.md).


---

## Landing path

### # Graft benchmark: the landing path

| | |
| --- | --- |
| machine | cloud VM 4 vCPU / 16 GiB, XFS loop volume |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | xfs, reflinks supported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 2 per method, on a fresh Root clone and a fresh bare `origin` each time |
| load average at start | 1.28, 1.58, 2.09 |
| command | `./target/release/graft-bench landing --graft /workspace/graft/target/release/graft --work /home/user/.capy/work/bench-fs/mnt/xfs/fuse --out /tmp/fuse-landing --machine cloud VM 4 vCPU / 16 GiB, XFS loop volume --fixtures small,tree-10k --runs 2 --methods graft,graft-fuse,worktree` |

The same change (one edited file and one new file) is made in each method's workspace.
**land-branch-push** is `graft materialize --branch --push` against `git add`, `git commit` and
`git push` of that branch. **merge-to-main** is `graft integrate` against `git merge --no-ff`
followed by the same test gate, so both sides run the same work. Every method's pushed branch
and merged `main` are compared by tree hash: the same change must produce the same content.

## small

| operation | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |\n| land-branch-push | 132 ms ±57% ⚠ | 185 ms ±40% ⚠ | 238 ms ±20% ⚠ |
| merge-to-main | 1.55 s ±14% ⚠ | 1.50 s ±21% ⚠ | 251 ms ±3% |

## tree-10k

| operation | graft | graft-fuse | worktree |
| --- | ---: | ---: | ---: |\n| land-branch-push | 244 ms ±38% ⚠ | 193 ms ±43% ⚠ | 493 ms ±36% ⚠ |
| merge-to-main | 3.01 s ±10% ⚠ | 3.02 s ±8% | 310 ms ±56% ⚠ |

## Same change, same content

- small land-branch-push: every method produced tree `c2a5110febeed88e2a9e7a8f3772486bc295b7be`
- small merge-to-main: every method produced tree `c2a5110febeed88e2a9e7a8f3772486bc295b7be`
- tree-10k land-branch-push: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`
- tree-10k merge-to-main: every method produced tree `aca1e520cbbfcf83f60f52d7240730de98f8cad9`

Every method produced identical content on every fixture.
