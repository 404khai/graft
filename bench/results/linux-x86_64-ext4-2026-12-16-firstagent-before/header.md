# Graft benchmark: grafts vs git worktrees vs full clones

| | |
| --- | --- |
| machine | unspecified |
| OS | Linux 6.1.158+ (x86_64) |
| CPU | AMD EPYC, 4 threads |
| filesystem | ext4, reflinks unsupported (dedicated volume) |
| graft | graft 0.2.1 |
| git | git version 2.56.1 |
| node / npm | v24.22.3 / 11.19.1 |
| runs | 3 (after one discarded warm-up cell per fixture and method); cells with fewer than 5 agents repeat until they have 5 timed creations |
| load average at start | 1.33, 1.58, 1.64 |
| command | `/tmp/graft-before/target/release/graft-bench run --graft /tmp/graft-before/target/release/graft --work /tmp/fs/mnt/ext4/work/bench --out /tmp/graft-before/bench/results/firstagent-before-ext4 --machine  --fixtures small,tree-10k --agents 1,4 --methods graft,worktree --runs 3` |

Each cell creates N workspaces one after another from the same fixture.
**create** is the workspace command alone. **ready** (first agent, and median of the later agents) adds `npm ci --offline` (worktree and clone need one per workspace; grafts reuse a `node_modules` layer that the first graft builds) and a passing `npm test`. **disk added** is the drop in free space on the volume with all N workspaces present, including Graft's layer cache and index. Local clones hardlink git objects, as `git clone` does by default. Values are medians over runs, ± the spread ((max − min) / median).
