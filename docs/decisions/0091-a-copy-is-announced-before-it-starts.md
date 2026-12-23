# 0091: a copy is announced before it starts

Status: accepted

## Context

On a filesystem without reflinks every graft copies Root's working tree. The
warning that says so ("copying 6,888 files (188.3 MiB) instead of reflinking
them") was emitted by the cloner, from inside `create_worktree`, as soon as
two things were both known: that reflinks are impossible, and how many files
and bytes the plan holds. The second is known before any file is written. The
first was learned from the filesystem itself — at the first `FICLONE` that
failed, which happens while other workers have started copying.

A field report read that as "it copies the whole tree, then tells you". On
main the ordering is usually right — measured at 341 ms of a 4,024 ms `graft
new` — but only because the first clone fails early; the notice wins a race
it should not be in. And `--json` carried no copy figure at all: an agent
reading the JSON saw `copied: 7605` and had to infer the reason and the cost.

## Options considered

**Keep the notice in the cloner and document the race.** Cheap, and leaves
the one thing the message is for — a decision made before the cost is paid —
dependent on how fast the first clone fails.

**Announce inside `create_worktree` after the index is written.** Still before
the first copy, and still not "before any work": the index and the git
directory are already made, and the caller cannot put the figure in its JSON
until the call returns.

**Probe up front, in the backend, and let the command say it.** The
filesystem probe already exists (`graft doctor`, `graft init`) and the size is
already extractable from the object store's trees (`Repo::checkout_size`,
about 12 ms for 6,607 files). Both are cheap enough to run before anything is
created, and then the decision is a fact rather than a race.

## Decision

`ReflinkBackend::copy_outlook` answers, before a graft is created, whether
the checkout will copy and what that costs: it compares filesystems, probes
reflinks in the mounts directory, and sizes the base tree from the object
store. `graft new` asks it first and, when the answer is a copy, prints the
warning before the tree is created, with the same wording and figures as
before but from the object store. `--json` carries the same figure as `copy
{reason, files, bytes}`, present only when the tree is copied.

`ReflinkBackend::create` uses the same probe to build a copy-only cloner, so
a copying graft no longer attempts a `FICLONE` per file before falling back.
When the outlook says nothing (the probe itself failed) the old behaviour
stands: the cloner announces when it first knows, and nothing is lost but the
ordering guarantee.

## Consequences

- The warning is now printed before the first file is created, not merely
  before the copy finishes, and the figure an agent reads is the one on disk.
- A copying `graft new` pays one probe (a scratch file cloned in the mounts
  directory) and one tree walk of the object store, about 400 ms on a
  7,605-file repository with a cold object cache, before its 1.9 s copy. A
  reflink-capable filesystem probes and stops there.
- The cloner's own notice still fires for a copy nobody predicted — a
  filesystem that reflinks most files but not all — so the message cannot be
  lost by the change, only moved earlier.
