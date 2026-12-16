# 0064: Stage a landing by stat, not by `git add -A`

Status: accepted

## Context

A landing stages the checkout before committing it: whatever the gate wrote is
part of the change (docs/blueprint.md), so the whole worktree has to be
compared with the index after the gate has run.

`git add -A` makes that comparison with git's racy-git rule: an entry whose
modification time falls in the same whole second as the index file is rehashed
rather than trusted, because a write in that second could have left mtime and
size unchanged. The landing bay (ADR 0063) is written a fraction of a second
before it is staged, so *every* file in it is in that second, and the first
staging of every landing hashed the whole tree: 400-650 ms on the benchmark's
10k-file fixture, measured at up to 3.9 s on a busy volume (ADR 0063's
profiling table). It is the largest single cost left in `graft integrate`.

## Options considered

- **Keep `git add -A`.** Correct, and what the number one loss is made of.
- **Set the index file's mtime into the future** so entries are not racy. That
  is exactly the case racy-git exists to catch: a write in the same second
  with the same size would then be missed, and a landing would silently drop
  what the gate wrote.
- **Backdate the files it creates** by a second. Same hazard, and it lies about
  the checkout's timestamps to every other tool.
- **Use the comparison Graft already has.** `graft status` compares stat data
  (mtime with nanoseconds, size, ctime, inode, mode) and hashes a file only
  when that data differs, then stages just those paths.

## Decision

`integrate` stages with `GraftRepo::changed_paths` — the same status engine as
`graft status`, over the index instead of a base tree — and one
`git add -A --pathspec-from-file=- --pathspec-file-nul` over exactly those
paths, so a deletion, a new file and a chmod all stay one process. Paths the
status lists only because the index already differs from HEAD (a deletion
something else staged) are left out: there is nothing to stage and `git add`
refuses a pathspec that matches nothing.

The guarantee does not change: every difference between the worktree and the
index is staged, including what the gate wrote. What changes is how the
comparison decides: ctime is compared (git does too, unless
`core.trustctime=false`), so an edit that restores its mtime and keeps its size
is still caught and hashed.
`integrate::a_gate_edit_with_a_restored_mtime_still_lands` is the regression
test: the gate rewrites a tracked file to the same length and puts its mtime
back with `touch -r`, and the landing must carry the new content.

## Consequences

- A first landing in a fresh Root on the 10k-file fixture: 4.31 s → 2.21 s
  (median of four interleaved rounds, XFS, same machine). On 250 and 1 000
  files the change is within noise, because the cost it removes is
  proportional to the bytes rehashed.
- The remaining racy cost is gone for a landing whose bay predates it by more
  than a second — a queue of grafts after the first, and any later landing in
  the same Root.
- Staging now costs one status walk (stat only for the files whose metadata
  matches) plus one `git add`, and the walk is shared with what `integrate`
  already does to find the graft's changes: the same comparison, run against
  the index instead of the base tree.
- `git status` inside a graft, and `graft status`, are unchanged.
- No on-disk format change: the index is written by git as before.

## Correction: the index's `ctime` is a birth time (graft#121)

The paragraph above says ctime is compared and an edit that restores its mtime
is therefore caught. It is not, on either supported platform, and the
regression test only passed on Linux by way of git's racy window.

`GraftRepo` records each index entry's stat through `gix`'s
`Stat::from_fs`, which fills the `ctime` field from the file's **birth time**
(`Metadata::created()`), not from the inode change time, and gix's own status
comparison reads the current file the same way. A process that rewrites a file
in place to the same length and puts its mtime back with `touch -r` therefore
leaves size, mtime and the recorded "ctime" all identical, and the file reads
as clean. On Linux the edit was still caught while the bay's index was inside
git's racy window; on APFS it was not, and `test (macos-latest)` failed
`integrate::a_gate_edit_with_a_restored_mtime_still_lands` with the edit
missing from the landing (`commit_count` 1, expected 2).

The fix keeps the stat pass and adds a second, independent criterion. The
landing takes `GraftRepo::change_times` — every tracked file's **inode change
time**, `MetadataExt::ctime`, which no process can set back — immediately
before the test gate runs, and `GraftRepo::changed_paths_after` adds every
tracked path whose change time differs from that snapshot. Those paths are then
content-compared by the same one `git add`. Comparing two snapshots of the same
stamp rather than a stamp against the caller's clock is what makes it exact: a
clock reading and a filesystem stamp are not the same quantity, and an earlier
draft of this fix that compared against the wall clock passed on one macOS run
and failed on another. The cost is two `stat` sweeps of the tracked tree, which
an interleaved A/B on the 10k-file fixture could not separate from noise
(median 1 634 ms → 1 581 ms for a first landing, four rounds each).

`graft-root`'s `changed_paths_after_finds_a_same_size_write_that_restores_its_mtime`
covers that criterion directly: it asserts the sweep reports the file rather
than asserting what the plain stat pass does, since that depends on the racy
window.
