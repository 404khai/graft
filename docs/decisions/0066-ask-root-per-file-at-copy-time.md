# 0066: Asking Root about a file when a graft copies it, not before

Status: accepted

## Context

`graft new` copies each file of the base tree from Root's working tree when
Root's copy holds exactly the blob the base names, and writes it from the
object store otherwise. Deciding that used to start with a status walk of
Root's whole tree (`root.dirty_paths()`): a `gix` status with untracked files
and rewrites off, which stats every tracked file, hashes the ones git calls
racy, and returns the paths whose working-tree copy differs from Root's index.

At 100 000 files that walk is the largest fixed cost of creating a graft
(GRAF-22 measured ~200 ms; here 118–133 ms on a loop-mounted XFS volume,
against a 2.0 s creation). The walk is stat-bound, not machinery-bound: 100 000
`statx` calls cost about 100 ms on that volume whether `gix` or this code makes
them, and on a loop device they do not speed up with threads.

The question the walk answers, though, is only needed for files the graft will
actually copy, and the copy path already asks a related one: after copying, it
stats the source again to prove Root did not rewrite the file during the copy.

## Options considered

1. **Keep the walk.** Correct, and it is what `git status` does. Costs a stat
   per tracked file before any copying starts, on the main thread.
2. **Drop it and trust the copy-time stat.** Wrong: git's racy-git rule says an
   entry modified in the same second the index was written cannot be trusted on
   its stat alone. A file modified then would be copied and its stale stat would
   look intact. This is also the fastest-looking and most dangerous option:
   `graft new` would silently produce a graft holding uncommitted content.
3. **Verify in the copy itself.** Before copying a file, compare the source's
   stat with the one Root's index recorded; if the entry is racy, hash the file
   and compare with the entry's object id. Only then copy, and keep the existing
   post-copy check for a rewrite during the copy.

## Decision

Option 3. `plan` keeps only the merge walk over the two indexes (Root's entries
matched to the graft's in path order) and records, for each file it could copy,
the stat Root's index holds and whether that entry is racy. The copy worker
asks `root_copy_is_intact` first, and the status walk is gone.

The racy hash is a hash of the file as it is on disk (`blob <len>\0` and the
bytes). When a clean filter or eol conversion applies, that hash differs from
the blob, so the file is written from the object store. That direction is the
safe one — never a false match, occasionally a copy that was possible — and it
is what keeps this change from needing git's filter machinery in the copy path.

## Consequences

- Creating a graft at 100 000 files: planning went from 140 ms to 23 ms, and
  `graft new` from 2.06 s to 1.99 s (median of six alternating rounds against
  the previous build, ±10 % spread). At 10 000 files and on the Node fixtures
  the difference is inside the spread.
- The cost of the check is now one stat per copied file, charged to the worker
  that copies it, and overlapped with copying. Nothing is copied twice: a file
  Root has modified is still never copied (`dirty_root_files_come_from_the_object_store`).
- A racy file that is unchanged is copied after one extra hash of its contents.
  A racy file with a clean filter is written from the object store, which is
  slower than copying it but cannot be wrong.
- The `FileCloner::will_clone` notice still counts every file that *could* be
  copied, so a copy-fallback warning can over-state its size by the files Root
  has modified. The counts printed after a create are the real ones.
- Root's status walk is no longer a cost of creating a graft, so the next
  largest item at 100 000 files is the copy itself.
