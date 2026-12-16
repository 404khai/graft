# graft new without reflinks: copying out of Root's working tree

On ext4 `graft new` copies every file out of Root's working tree instead of
reflinking it. This is the create-time cost of that path at 1k to 100k
files, before and after the change in [ADR 0056](../../docs/decisions/0056-copying-on-filesystems-without-reflinks.md),
against `git worktree add --detach` on the same volume.

Machine: cloud VM, AMD EPYC, 4 vCPU, 15 GiB RAM, Linux 6.1.158. Volume: a
dedicated 24 GiB ext4 loop filesystem with no reflink support. `before` is
`main` 5c8b13e, `after` is the change; 7 samples each, alternating, every
sample preceded and followed by `sync` so delayed allocation cannot hide a
write. Spreads (max − min)/median were 6–29 %; the full samples are in
`ab.csv`.

## Create time

| fixture | files | size | before | after | change | `git worktree add` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `fx-1000` | 1 000 | 10 MB | 53 ms | 46 ms | −13 % | 76 ms |
| `fx-10000` | 10 000 | 98 MB | 291 ms | 214 ms | −26 % | 577 ms |
| `fx-tiny100k` | 100 000 | 16 MB | 2 628 ms | 1 605 ms | −39 % | 3 641 ms |
| `fx-100000` | 100 000 | 925 MB | 4 307 ms | 2 371 ms | −45 % | 6 267 ms |

After the change a graft is created 1.7× (1k), 2.7× (10k), 2.3× (100k tiny)
and 2.6× (100k mixed) faster than `git worktree add --detach` on this
volume; before it, 1.4× to 2.0×.

A second pass over the two 100 000-file fixtures on the final binary (5
samples each) reproduced it: 2 528 → 1 557 ms (160 B files) and
3 117 → 2 110 ms (925 MB).

## Where the time went (100k files of 160 bytes)

`strace -f -c` over one `graft new` on `fx-tiny100k`, same fixture, per
syscall:

| syscall | before | after |
| --- | ---: | ---: |
| `openat` | 200 194 | 200 197 |
| `newfstatat` | 400 013 | 100 013 |
| `statx` | 301 241 | 101 245 |
| `copy_file_range` | 200 002 | 100 002 |
| `close` | 200 125 | 200 128 |
| `fchmod` | 100 001 | 1 |
| `fstat` | 64 | 200 064 |
| `mkdir` | 1 017 | 1 017 |
| **total** | **1 405 282** | **905 336** |

Two path stats per file were replaced by one `fstat` on the descriptor the
copy already held, the `fchmod` per file went away (the file is created with
its final mode), `copy_file_range` is called once per file with the length
from the index instead of twice, and the pass that stat'd every file again
for the index is gone: the stat now comes from the file the copy wrote.

`create_worktree`'s stages at 100k files, single samples of each binary:
"stats collected" (the pass that stat'd every file for the index) went from
493 ms to 1 ms, and the copy itself ("files materialized") from 3 270 ms to
1 916 ms, because workers no longer share directories.

## Scheduling, measured on its own

The same tree copied with a C harness that only copies (no index, no git),
4 threads, 100 000 files:

| dispatch | 160 B files | mixed, 925 MB |
| --- | ---: | ---: |
| round-robin over one cursor (what `graft` did) | 2 337 ms | 3 124 ms |
| whole directories per worker (what `graft` does now) | **989 ms** | **1 727 ms** |

ext4 serialises dentry inserts per directory, so threads that share a
directory mostly wait for each other. Single-threaded, the same copy takes
3 467 ms (`copy_file_range`), 3 448 ms (`sendfile`) and 3 744 ms
(`read`/`write`) for the tiny fixture, and 6 242 / 5 295 / 5 649 ms for the
925 MB one: the primitive matters less than how the work is spread.

## Reflink path

The change also applies where reflinks work. Same harness on a 16 GiB XFS
volume (`mkfs.xfs -m reflink=1`, loop-mounted), 5 samples each
(`ab-xfs-reflink.csv`):

| fixture | before | after | change | `git worktree add` |
| --- | ---: | ---: | ---: | ---: |
| `fx-10000` | 1 149 ms | 427 ms | −63 % | 739 ms |
| `fx-tiny100k` | 9 966 ms | 3 147 ms | −68 % | 6 817 ms |

Both runs reflinked every file (`100000 files reflinked, 0 copied`), so this
is FICLONE with the new scheduling and the stat pass gone.

## What did not change

The copy still duplicates the whole tree on ext4: `graft ls` reported a
graft of `fx-100000` at its full size. A graft on a filesystem without
reflinks is as heavy as a worktree; making it lighter needs the lazy
backends, which are slower inside the workspace (see the gate in
`linux-x86_64-ext4-workloads`).
