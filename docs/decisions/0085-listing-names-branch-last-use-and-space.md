# 0085: A listing says which branch a graft lands on, when it was last used, and what pruning frees
Status: accepted

## Context

A field report (MONI-1, macOS APFS, graft 0.4.0) had a Root at 46 GB with one
graft, `try-calendar`, at 26 GB, and no safe way to decide whether to prune
it: `graft ls` printed name, base, state, changed files and disk, and
`graft doctor` printed capabilities and schema versions, with no disk
accounting and no time anywhere. The person's own words: a BRANCH column and
a last-use column would make pruning that 26 GB graft safe.

The facts were mostly there. `graft new` records the ref it was based on
(`base_ref`, ADR 0073), `landed()` resolves the branch and commit an
integrated graft went to from the integrate queue, and `graft ls --json`
already carried `branch` — the graft's own HEAD, `graft/<name>` — which is
not a branch its work lands on and reads like one. Nothing recorded a
last-used time: a reflink graft is written by git, so it has no op log at
all, and `graft doctor` never measured anything.

## Options considered

**Where the branch comes from.** The graft's HEAD (`graft/<name>`) is what an
agent commits to inside the graft; it is not where the work ends up and is
already in `--json`. Reporting it as BRANCH would answer the wrong question.
The branch it was cut from (`base_ref`) and, for a landed graft, the target
the integrate queue recorded (`last_landed().target`) are the two answers a
person actually wants, and each is already persisted.

`base_ref` is a ref, not necessarily a branch: `--from v1.2.3` or `--from
<sha>` records a tag or a commit. Showing that under a BRANCH heading would
be a small lie in exactly the case where the person is checking for one. So
the ref is resolved to a branch (a local or remote-tracking one) before it is
shown, and dropped when it names neither.

**Where the last-use time comes from.** Three sources exist and each misses a
case: the record's `updated_at` (creation, state changes), the newest op log
entry (virtual grafts only), and the newest mtime in the working tree (any
reflink graft, but only by walking it). Taking the newest of the three and
naming which one won costs one walk that `graft ls` already does to measure
disk, and answers honestly for every backend.

Reads are not observable: no process tells graft that an agent ran `rg` in a
graft. A graft whose files nobody wrote since it was built shows the time of
that build — which is the case that matters for pruning, because a graft
being read is a graft whose files have an mtime from before.

**How to split shared from freed bytes.** A graft's unchanged files are
reflinks of Root's, and its dependency layers are reflinks (or copies) of the
layer cache. `tree_usage` reports both the allocated bytes of a tree and the
sub-block of them that no other file shares, from `FIEMAP`/`ATTR_CMNEXT`
(reflink extent flags) and `st_blocks`. `allocated - unshared` is exactly the
part pruning leaves behind, so doctor reports the three numbers rather than
one total that would overstate what a prune gains.

## Decision

`graft ls` gains a BRANCH column and a LAST USED column, and `--json` gains
`landing_branch`, `landing_branch_source` (`base_ref` or `landed`),
`last_used_at` and `last_used_source` (`working tree`, `op log` or `record`).
BRANCH is the branch the graft's work landed on for an integrated graft, else
the branch it was cut from, else absent. A column is printed only when at
least one graft has something under it, and the first five columns keep their
order so existing output stays parseable. The time shows as a coarse age
(`3d ago`), with the exact instant in `--json`.

`graft doctor` gains a `space` block per Root, measured without opening (or
migrating) any Root: Root's working tree and `.git` reported as Root's own,
graft data (database, delta blobs, layer cache, logs) apart from them, then
every graft of the Root, largest first, with the bytes it occupies, the bytes
pruning frees and the bytes shared with Root and the layer cache. `--no-space`
skips it, and `--json` carries the same numbers under `space`.

Nothing about what counts as a graft, what the delta holds, or what prune
considers in use changes.

## Consequences

The walk `graft ls` already paid for disk measurement now also answers when
the graft was last written; `--no-disk` skips it and the time falls back to
the graft's record, which `last_used_source` names. Doctor's accounting can
take a second per large Root, hence the flag. A virtual graft is not walked:
its files are served, its writes are delta blobs already counted in the
Root's graft data, and it is reported as unmeasured rather than as costing
zero.
