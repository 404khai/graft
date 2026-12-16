# Staging without git's racy-index rehash

`landing.md` here and in `../linux-x86_64-xfs-2026-12-16-stat-before/` are the
landing suite run with two binaries on the same machine, same volume, same
cells: `stat-before` is `main` 06addb6 (the landing bay of ADR 0063, which
still staged with `git add -A`), `stat-after` replaces that with the stat-based
pass of ADR 0064.

| fixture | before (`merge-to-main`) | after | worktree, before / after |
| --- | ---: | ---: | ---: |
| tree-10k | 2.94 s | 1.87 s | 0.47 s / 0.32 s |
| small | 1.24 s | 1.15 s | 0.33 s / 0.38 s |
| rust | 3.19 s | 3.51 s | 2.98 s / 3.07 s |

The rust row is `cargo test` on both sides (~2.9 s of it) and moved the wrong
way inside its own noise; the focused measurement below is the clearer one.
The machine was loaded during this run (load average ~2.5 on 4 vCPUs), which
is why the worktree baseline also moved between the two runs.

## First landing in a fresh Root, interleaved

One landing per fresh Root on tree-10k, XFS, the two binaries alternating
round by round so drift hits both:

| round | `main` 06addb6 | stat pass |
| --- | ---: | ---: |
| 1 | 2.58 s | 2.10 s |
| 2 | 4.15 s | 2.40 s |
| 3 | 4.89 s | 2.05 s |
| 4 | 4.47 s | 2.22 s |
| median | **4.31 s** | **2.21 s** |

The same measurement on the two smaller fixtures (one landing, gate `true`),
median of three interleaved rounds:

| fixture | before | after |
| --- | ---: | ---: |
| rust (250 files) | 695 ms | 570 ms |
| small (1 000 files) | 985 ms | 942 ms (inside the noise of ±150 ms) |

That is the shape of the change: it removes a cost proportional to the bytes
git rehashes, so it shows on a big tree and disappears on a small one.

## What it removes

`git add -A` refreshes the index with git's racy-git rule, which rehashes every
entry whose modification time falls in the same whole second as the index file.
A checkout written a moment earlier has all of its files in that second, so the
first staging after a landing pays a full hash of the tree: 400-650 ms on
tree-10k here, and up to 3.9 s when the volume was busy. The replacement asks
the same comparison `graft status` uses for the paths that differ (stat data
first, hashing only what differs) and stages exactly those paths in one
`git add -A --pathspec-from-file=-`.

The hazard that makes this safe to do is that mtime alone is forgeable: a file
rewritten to the same length with its mtime put back looks unchanged to a
comparison that only looks at mtime and size. The comparison also looks at
ctime (which no process can set) and hashes the file when it differs, and
`integrate::a_gate_edit_with_a_restored_mtime_still_lands` proves the landing
carries such an edit.

## Reproducing

```sh
graft-bench landing --graft <binary> --work /mnt/graft-bench/mnt/xfs/bench \
  --out bench/results/<label> --fixtures tree-10k,small,rust --runs 3 \
  --machine "cloud VM 4 vCPU / 16 GiB, XFS loop volume (reflinks supported)"
```
