# `graft integrate` before and after the landing bay

`landing.md` in this directory is the landing suite's own report (this
note is shared with `linux-x86_64-xfs-2026-12-16/`, which has the XFS
numbers; the table below is the ext4 run)
(`bench/run.sh --suite landing --landing-fixtures tree-10k,small,rust
--runs 3`). This file is the extra context for the `merge-to-main` rows:
what changed, what the remaining time is spent on, and what a Root pays
once rather than per landing.

## Same machine, same cells

`main` before ADR 0063 (corrected environment: `bench/results/linux-x86_64-<fs>-2026-12-16-before/`)
against the branch after it, one `bench/run.sh` each, alternating methods.
Both sides run the same test gate (`--test true` for the plain trees, so
the gate is not what differs).

| fixture | method | before | after | worktree, after |
| --- | --- | ---: | ---: | ---: |
| tree-10k | XFS | 2.78 s | 1.52 s | 0.44 s |
| tree-10k | ext4 | 2.17 s | 1.03 s | 0.39 s |
| small | XFS | 1.36 s | 0.70 s | 0.28 s |
| small | ext4 | 1.14 s | 0.67 s | 0.24 s |
| rust | XFS | 2.67 s | 2.09 s | 1.86 s |
| rust | ext4 | 2.50 s | 2.02 s | 1.81 s |

The rust fixture is `cargo test` on both sides, which is why its two
columns differ by little: the gate is ~1.8 s of both.

## Where the remaining time goes (tree-10k, XFS, this machine)

Measured with `GRAFT_LOG=graft::timing=debug graft integrate ...`, medians
of the steps a run reports:

| step | first landing in a Root | a later landing |
| --- | ---: | ---: |
| check out the bay | 215-290 ms | – |
| git rehashing a freshly written index (inside stage) | 400-650 ms | – |
| reset the bay to the target's head | – | 75 ms |
| Root's dirty-tree check (`--update-checkout`) | 270 ms | 27 ms |
| find the graft's changes, list its commits | 70-180 ms | 50-180 ms |
| replay the graft's commits (fetch, diff-tree, commit) | 280-460 ms | 280-460 ms |
| test gate | 51 ms | 51 ms |
| stage, commit, copy objects, fast-forward Root | 120-180 ms | 120-180 ms |

The first two rows are what a Root pays once. `git merge --no-ff` pays
neither because the worktree it merges into already exists and its index
is warm; `git worktree add`, which is the same materialisation, is charged
to the baseline's untimed setup.

## A queue of four grafts (tree-10k, XFS)

`graft integrate --onto land a b c d` with four committed one-file grafts,
three rounds, page cache warmed first:

| binary | rounds | median |
| --- | --- | ---: |
| `main` | 3.96 s, 3.95 s, 4.59 s | 3.95 s |
| this branch | 2.74 s, 2.46 s, 2.87 s | 2.74 s |

## Reproducing

```sh
bench/run.sh --suite landing --landing-fixtures tree-10k,small,rust --runs 3 \
  --work /mnt/graft-bench/mnt/ext4/bench --label <label> --date <date> \
  --machine "cloud VM 4 vCPU / 16 GiB, ext4 loop volume (no reflinks: copy fallback)"

GRAFT_LOG=graft::timing=debug graft integrate <graft> --test true --update-checkout
```
