# Asking Root about each file when a graft copies it (ADR 0066)

Before: `graft 0.2.1` at `328da13` (#118). After: the same tree with
`root.dirty_paths()` replaced by a per-file check in the copy path. Six
alternating rounds per fixture, identical volumes and fixtures, medians.
`ab.csv` holds every sample.

| fixture | before | after | change |
| --- | ---: | ---: | ---: |
| tree-100k | 2.060 s | 1.985 s | −3.6% |
| tree-10k | 0.315 s | 0.280 s | −11% |
| small (Node, 1k) | 0.490 s | 0.495 s | +1% |
| medium (Node, 30k) | 2.095 s | 2.220 s | see below |

Peak RSS is unchanged (65.6 MB at 100k, 18.3 MB at 10k, 103 MB on `small`,
which is `npm ci`; see the attribution in the sibling directory).

The medium cell looks like a regression and is not one: it is the fixture whose
create is dominated by `npm ci`, and the second command in a pair systematically
runs faster on this volume. Reversing the order gives 2.285 s for the new build
against 2.375 s for the old, so the two are within the spread of each other.

## Where the time came from

Planning a graft at 100 000 files, by its own `graft::timing` steps:

| step | before | after |
| --- | ---: | ---: |
| read Root's index | 12 ms | 12 ms |
| status walk of Root (`dirty_paths`) | 118–133 ms | — |
| merge walk of the two indexes | ~10 ms | ~11 ms |
| **planning total** | **~140 ms** | **23 ms** |
| `graft new`, end to end | 2.06 s | 1.99 s |

The walk is stat-bound: 100 000 `statx` calls cost about 100 ms on this
loop-mounted volume whether `gix` or this code makes them, and they do not
speed up with threads on a loop device. So the change does not remove the
stats, it moves them: each copied file is checked on the worker that copies it,
alongside the copy, and nothing is copied that Root has modified.

## What was kept

- A file Root has modified is still never copied
  (`dirty_root_files_come_from_the_object_store`).
- A clean checkout still clones every clean file from Root's working tree
  (`creates_a_clean_checkout_sharing_roots_objects`), including in a
  just-committed Root, where every entry is racy and git's rule is to hash the
  file rather than trust its stat.
- The post-copy stat check that catches Root rewriting a file during the copy
  is unchanged.

## Reproduce

```sh
target/release/graft-bench fixture tree-100k /tmp/fs/mnt/xfs/fixtures
bench/first-agent/create-ab.sh OLD_GRAFT NEW_GRAFT before after tree-100k 6
```
