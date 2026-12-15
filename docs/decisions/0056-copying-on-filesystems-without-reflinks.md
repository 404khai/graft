# 0056: Copying on filesystems without reflinks

Status: accepted

## Context

On a filesystem with reflinks (btrfs, XFS with `reflink=1`, APFS) `graft new`
recreates the base tree by cloning each file, so the graft shares its data
blocks and creation is a metadata operation. On ext4 — the root filesystem of
most Linux cloud images, and therefore of the machines agents run on — there
is no reflink, and `graft new` copies every file out of Root's working tree
with a warning that the graft will use its full size.

That copy is the whole create path on the platform most agents use, and it
was doing more work per file than it needed to. Measured on a dedicated
ext4 volume with 100 000 files (`bench/results/linux-x86_64-ext4-copy-path/`),
one `graft new` made 1 405 282 syscalls: two path stats per file to decide
whether Root's copy was safe to clone and whether it changed while being
copied, two `copy_file_range` calls per file (one to copy, one to discover
EOF), a `fchmod` per file, and then a serial pass over the whole tree that
stat'd every file again to fill the index. The copy also pulled one file at a
time from a shared cursor, so all workers created files in the same
directories at once.

## Options considered

Measured on the same 100 000-file tree (16 MB of 160-byte files; "mixed" is
925 MB of 512 B–256 KiB files), 4 threads:

| option | create | disk added | verdict |
| --- | ---: | ---: | --- |
| directory-sharded parallel copy | 989 ms tiny / 1 727 ms mixed | full size | **chosen** (was 2 337 / 3 124 ms round-robin) |
| `copy_file_range` with a known length | 3 467 / 6 242 ms single-threaded | full size | **chosen** (`sendfile` 3 448 / 5 295 ms, `read`+`write` 3 744 / 5 649 ms) |
| hardlink farm (`cp -al`) | 1 719 ms | 4 MB | rejected: a write inside the graft changes Root's file |
| overlayfs with Root as the lower layer | 11 ms (mount only) | upper layer only | rejected: needs `CAP_SYS_ADMIN` |
| lazy virtual graft (`--backend fuse`) | O(1) | only what changes | not a default: reads and workloads inside are far slower |

Hardlinks break the guarantee that a graft's writes never reach Root or
another graft. That is not a corner case: `printf` over a hardlinked file, a
`sed -i`, or an editor writing in place all truncate and rewrite the shared
inode. Verified on this tree — after `cp -al`, rewriting one file through the
copy changed the source's contents.

overlayfs is otherwise the right shape: a mount of the base tree as a lower
layer takes 11 ms, costs no disk until something is written, and served a
100 000-file walk as fast as plain ext4 (`find` 103 ms against 100 ms).
Two things rule it out. An unprivileged overlay mount only exists inside its
own mount namespace (`unshare -Urm` works on this kernel, 6.1), so an agent's
shell could not see the graft without a mount in the host namespace, which
needs root or a setuid helper — AGENTS.md forbids both. And the lower layer
would be Root's live working tree: Root keeps moving as work integrates, so
a live graft's view would change under it, breaking the guarantee that a
graft is pinned to its base commit.

The lazy backend is the real answer to the disk question and already exists
(`graft new --backend fuse`); its create is O(1). It is not the default on
ext4 because everything an agent then does inside the graft pays for it:
`rg` 29× slower, writes of 10 000 small files 46× slower, a cold build 8×
slower (bench/results/linux-x86_64-ext4-workloads). Making that cheap is
FUSE passthrough and the rest of Phase 8, not this change.

## Decision

Copy the tree, but stop doing redundant work per file:

- **Dispatch whole directories.** Files are grouped by their directory
  (capped at 256 per group) and a group is handed to one worker. ext4
  serialises dentry inserts per directory, so a shared cursor makes workers
  contend; grouping is 2.4× faster for tiny files and 1.8× for large ones.
- **Take stats from the descriptors the copy used.** `FileCloner::clone_file`
  now returns the open source and destination files. The destination's stat
  is the index entry; the source's stat, taken after the copy, proves Root
  did not rewrite the file mid-copy — the same guarantee as the two path
  stats it replaces, with one `fstat` instead of two `lstat`s. The serial
  index pass disappears, and its `skipped` collision handling stays.
- **One `copy_file_range` per file**, sized from the index instead of read
  until EOF, falling back to `read`/`write` where the kernel cannot copy
  ranges.
- **Create files with their final mode.** The copy opens the destination
  with the source's permission bits, so the `fchmod` per file is only needed
  when the umask cleared a bit the source had.

Files written from the object store take the same route: their stat comes
from the descriptor they were written through.

## Consequences

At 100 000 files the create path makes 905 336 syscalls instead of
1 405 282, and `graft new` takes 1 605 ms instead of 2 628 ms (−39 %) on tiny
files and 2 371 ms instead of 4 307 ms (−45 %) on 925 MB, against
`git worktree add --detach` at 3 641 ms and 6 267 ms on the same volume.

The reflink path benefits from the same change — FICLONE per file had the
same scheduling problem, and the stat pass was serial there too. On XFS:
−63 % at 10 000 files and −68 % at 100 000.

The copy still duplicates the tree, so a graft on ext4 remains as heavy on
disk as a worktree. That is now a known, measured gap rather than an
unexamined one: closing it needs a lazy backend fast enough to be a default,
which is tracked in Phase 8.
