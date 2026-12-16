# Graft benchmark: the landing path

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
