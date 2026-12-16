# 0073: A landing says what it wrote, and a dry run names it first

Status: accepted

## Context

An agent that runs `graft new`, edits, then `graft materialize --branch
--push` (or `graft land`, or `graft integrate`) has no way to tell, from the
output, whether its writes arrived. `graft new` said how many files it
reflinked, copied or wrote from git objects, but not the size of the tree it
made; materialize said which commit it made and pushed, but not how many
paths that commit changed. So the check an agent actually performed was
`git fetch` the pushed branch, then `git show --stat`, in another process,
against another clone. Field report Astrix (ASTR-1) on 0.2.1 names this
directly as "could not verify: did my writes survive without fetching?".

The same gap sat inside graft: a landing is one thing in three commands —
`materialize --branch` writes the graft's tree as one commit,
`integrate`/`land` write it as a run of commits — but nothing shared named
its result, and neither could be inspected before it happened.

## Options considered

- **Report an estimate from the graft's delta** (the paths `graft status`
  lists). Cheap, but wrong whenever the landing differs from the delta: a
  clean filter that turns an edit back into the bytes already there, a
  `--parent` that is not the graft's base, an append onto a branch that has
  moved. An agent trusting the number would be trusting a guess.
- **Report `git diff --stat` of the commit** (`files changed`). One line,
  but it collapses adds, modifications and deletes into a number and a
  churn figure that says nothing about which set landed.
- **A dry run that writes the tree, then reads the diff, then discards it.**
  Exact, and it breaks the promise: a dry run must not put objects in Root's
  object store, even objects git would later collect.
- **Report the tree-level truth and predict it read-only.** The set a
  landing writes is defined by the two trees (`parent` and the landing's
  commit), which git can name for a landing that happened, and gix can
  compare for one that has not.

## Decision

One vocabulary, in one place (`crates/graft-cli/src/landing.rs`): a landing
is `N paths (a added, m modified, d deleted)`, with each path and its `A`,
`M` or `D` in `--json` as `{paths, added, modified, deleted, changes:
[{path, status}]}`.

- `graft materialize --branch` prints `  landing: 12 paths (…)` after its
  commit line, and reports the same object in its new `--json`.
- `graft land` adds it as a step (`4. landing: …`) and to its JSON, and
  `graft integrate` prints it per graft and in each result.
- Every count comes from `git diff --name-status --no-renames <parent>
  <commit>` in Root: the set written to the branch, not an estimate of it.
  A rename is an add and a delete, as git names it without `--no-renames`
  off, and a typechange is a modification.

`graft materialize --dry-run` (the spelling `land` and `integrate` already
use, and this is a landing being sketched, so it is their word) prints the
same set for a landing that has not happened, and writes nothing: no blobs,
no trees, no commit, no branch, no push. It predicts by comparing the base
tree with the parent's tree, applying the graft's edits in memory
(`Repo::changes_with_edits` in `graft-root`), and comparing the file each
candidate path would hold: the same mode and the same bytes, after the clean
filters git would run. That is the tree `tree_with_edits` would write, read
instead of written.

The two must not drift, so `tests/e2e/materialize.rs` asserts the dry run's
set equals `git diff --name-status` of the commit the real run makes, for a
new branch, an `--append`, and a `--parent` that is not the base; and
`crates/graft-root/tests/tree_edits.rs` asserts the prediction equals the
diff of `tree_with_edits` committed on that parent, including a directory
turned into a file, a file turned into a directory, a mode change, a
symlink, and a clean filter that erases the edit.

`graft new` likewise reports the tree it made — `working tree: 812 files and
1 symbolic link, 12.4 MiB` — from data the checkout already has: the stat
each file was written with (`CheckoutStats.bytes`), and the plan that sized
the files it cloned. No extra walk.

## Consequences

- An agent verifies a landing from the command's own output, in the same
  process, without fetching anything.
- The dry run costs one tree walk over the graft's changed paths (plus, for
  `--append`/`--parent`, a diff of two trees), and nothing is written; it is
  cheap enough to run before every landing.
- A dry run with `--append` does not run the merge-based check that the
  real landing refuses on (it needs the tree); instead it names the
  branch's own changed paths as changes the landing would make, which is the
  same set the refusal reports.
- The landing report is one `git diff` per landing (one process, ~10 ms on
  the 10 000-file fixture), the same call `land` already made to stage its
  commit, so `land` and `integrate` pay nothing new.
- The size in `graft new` is git's own precision: a file larger than 4 GiB
  is capped in the index stat it comes from, and symbolic links are counted
  but not sized.
