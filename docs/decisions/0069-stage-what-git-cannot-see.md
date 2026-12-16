# 0069: Stage a gate's edit rather than ask git to notice it

Status: accepted

## Context

ADR 0064 staged a landing by stat instead of `git add -A`, and its correction
(graft#121, graft#123) added a second criterion for the one write a stat
comparison of the index cannot see: a gate that rewrites a tracked file in
place to the same length and puts its mtime back with `touch -r`. The landing
snapshots every tracked file's **inode change time** before the gate runs and
adds every path whose change time moved to what it stages.

That diagnosis was right and the fix was incomplete.
`integrate::a_gate_edit_with_a_restored_mtime_still_lands` still failed
intermittently on macOS. Measured on `macos-latest` with the landing repeated
40 times (`crates/graft-cli`'s e2e suite, ADR 0064's fixture and gate verbatim):
**8 of 40 landings dropped the gate's edit**. In all 8 the change-time sweep had
found the path and reported it to `git add`; in all 32 that passed, gix's own
index status had found it first and the sweep was not needed.

So the sweep was not the problem. `git add` is: it does not re-read a file
whose recorded stat data still matches, and the record keeps the inode change
time in **whole seconds**. A write that lands in the same second the entry was
recorded in, with its size and modification time unchanged — exactly the
`touch -r` gate — matches that record, so `add` leaves the file alone and
stages nothing. Graft had found the write, and then handed it to the one
component that was known to be blind to it.

Reproduced against git 2.56.1 without Graft: rewriting a file in place to the
same size and restoring its mtime, then `git add` and `git diff-index --cached
--quiet HEAD`, drops the rewrite in 20 of 40 rounds — the rounds whose change
time fell in the same second as the index entry. `git add --renormalize` drops
it at the same rate; the flag does not reach this shortcut.

## Options considered

- **Keep `git add` and trust the sweep.** What main did. Drops the edit
  whenever the seconds line up, which on APFS is one landing in five.
- **Hash the swept paths ourselves** (`git hash-object -w` per path, then
  `git update-index --cacheinfo`). Exact, but one process per path, and it
  re-implements the mode, symlink, directory and clean-filter handling `add`
  already has.
- **`git add --renormalize`.** Measured: identical behaviour, still drops it.
- **Touch the files** so their stat no longer matches. Mutates the tree and its
  timestamps to work around a comparison.
- **Forget the index entry, then add.** `git update-index --force-remove` drops
  the cached stat; `git add` then has nothing to compare and hashes the file.

## Decision

Before `git add`, staging drops the index entry of every changed path that
still exists on the worktree (`git update-index --force-remove -z --stdin`),
then stages them all with the one `git add -A` it already ran. A path with no
cached stat cannot be skipped, so whatever the file holds is staged, through
the same filters and mode handling as before. Measured on git 2.56.1:
4 of 40 staged in the 20-of-40 failure above become 40 of 40.

Paths that no longer exist keep their entry: `git add -A` needs it to record
the deletion, and a deletion cannot be hidden by a stat match. The change-time
sweep and the status walk are unchanged, so detection keeps its properties:
no wall clock enters the comparison, and a filesystem that reports a change
time is never asked whether a write was old enough to trust.

Cost: one `git update-index` process per landing that has anything to stage,
which spawns in a few milliseconds and runs before the `git add` that was
already there. It is timed as `integrate: forget`.

## Consequences

- A gate's edit lands every time, including a same-size rewrite that restores
  its mtime, on Linux and macOS. The macOS rate measured before this: 8 of 40;
  after: 0 of 40 (and 0 of 20 in each CI run since).
- Staging now depends on the index entry being dropped, not on how git
  classifies the file, so git could change its racy-git heuristics without
  changing this path.
- `assume-unchanged` and `skip-worktree` flags on a path the gate rewrote are
  dropped with its entry. A path whose worktree bytes changed is not a path
  those flags can still mean anything for.
- If `git add` fails after the entries were dropped, the index is left without
  them. The landing fails, the bay is marked dirty and reset on its next use,
  and Root is untouched — the same state a failed staging leaves today.
- `integrate::a_gate_edit_with_a_restored_mtime_still_lands` now repeats the
  landing 20 times, so a regression has roughly one chance in a hundred of
  passing unseen instead of one in five, and
  `integrate::a_gate_edit_of_any_shape_still_lands` covers the shapes
  `git add -A --force` used to catch for free: a chmod, a tracked file
  replaced by a symlink, one replaced by a directory, a write only a clean
  filter makes visible, and an untracked file.
