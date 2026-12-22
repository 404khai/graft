# 0088: init, land and ls say what they decided

Status: accepted

## Context

A field report from a team running Graft on a 205 MB, 6,888-file repository
on ext4, in a container with no reflink and no FUSE, found three places where
Graft left the operator to infer something it already knew:

- `graft init` registered the Root and wrote no `graft.toml`, but `graft
  radar --check` then said "behaviour checks are off: graft.toml has no
  [radar] test" — pointing at a file that did not exist, without saying which
  file or that it was absent. The schema had to be inferred.
- `graft land` chose a target branch and printed only the branch' name. The
  operator could not tell whether `[integrate] branch`, `--onto`, or Root's
  checked-out branch had chosen it, and so could not tell a wrong pick from a
  right one.
- The cost of every graft was invisible until `graft new` printed "copying
  6,888 files (188.3 MiB) instead of reflinking them". `graft ls` showed a
  DISK figure with nothing to compare it against, so ten agents silently cost
  two gigabytes.

## Options considered

**A commented starter `graft.toml` on `graft init`, or behind a flag.**
A `--template` flag keeps `git status` clean after init, but the complaint is
precisely that nobody knows the file is worth asking for. A flag nobody knows
about does not answer it.

**Where the "saves against a copy" figure comes from.** `graft ls` measures
unshared blocks per file with `FIEMAP` and sums the lengths of extents that
are not flagged `SHARED`. On a filesystem that cannot share blocks at all
(ext4), that sum is smaller than the allocated size of the same files by the
slack of their last block — 17% of a tree of small files. A savings column
computed from it would have claimed savings on filesystems where nothing is
saved, and the honest 0% is the figure an orchestrator needs.

**A target line, or a `--json` field only.** Machine readers need a field;
people read the first line of a landing. Both, additively.

## Decision

- `graft init` writes `graft.toml` containing every table Graft reads —
  `[[layer]]`, `[radar]`, `[integrate]`, `[sandbox]`, `[shell]`,
  `[blueprint.<name>]` — each commented out and explained in place, with the
  detected `[radar] test` for the project type shown commented. The file is a
  template, not a setting: every line is a comment, it declares no layer, no
  gate and no radar test, `graft trust` finds nothing to approve in it, and it
  behaves identically until a table is uncommented and committed. Settings
  that are per machine rather than per repository (`[fs] backend`, `[new]
  from`) are named in the file with where they actually live. An existing
  `graft.toml` is never touched, and `--no-template` opts out.
- `graft init` reports the filesystem capability it detected in one line and
  what it means for cost, with the size of a checkout of Root's HEAD counted
  from the object store's trees rather than by walking: "Filesystem ext4
  cannot reflink: every graft copies Root's working tree and costs its full
  size on disk (6607 files, 217.2 MiB), so ten grafts cost ten times that."
  `--json` carries the same facts as `filesystem {type, reflink,
  same_filesystem, backend, cost, checkout_files, checkout_bytes}`.
- `graft land` prints the target it resolved *and what resolved it* ("land
  alpha → dev (target from [integrate] branch in graft.toml)"), and
  `--json` carries `target_source` as `onto`, `integrate_branch` or
  `root_head`.
- `graft ls` gains a `SAVES` column: the share of a full copy of that graft
  that it does not use, `0%` included, and `full_copy_bytes`, `saved_bytes`
  and `saved_percent` in `--json`.
- For that figure to be true, a file with no shared extent now reports its
  allocated size as private rather than the summed length of its extents.
  Sharing is detected from the extents themselves, so ext4 reports a copy and
  a reflinked file still reports only the blocks it does not share.

## Consequences

- Every `graft init` leaves an untracked `graft.toml`. It is meant to be read
  and committed; until it is, it appears in `git status` but blocks nothing —
  landings check tracked changes, and an untracked file that a landing would
  write over is caught by `--allow-dirty`'s overlap check.
- `DISK` and the bytes a prune frees read slightly larger on filesystems
  without reflinks and for trees of small files, because they now count the
  last block of a file. On systems with reflinks the numbers are unchanged
  whenever a file is wholly private.
- `graft land --onto` still names a branch Root must already have checked
  out; it reports itself as the source rather than redirecting the landing.
  Redirecting a landing away from Root's checkout stays `graft integrate
  --onto`'s job.
- A virtual graft has no tree to compare against a copy, so its `SAVES` cell
  is `-`.
