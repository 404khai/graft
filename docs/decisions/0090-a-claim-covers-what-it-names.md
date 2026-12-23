# 0090: a claim covers what it names

Status: accepted

## Context

Three Telegraph crew threads reported the same thing from different angles: a
claim on a directory covered nothing. One thread ran `graft claim work
internal/security`, saw it accepted and listed by `graft claims`, and then
watched a sibling graft create `internal/security/limits.md` with no refusal
and no collision. Another claimed `docs/operations/configuration.md` and
expected a sibling that created `docs/operations/limits.md` to collide.

The behaviour was exact-path matching. Admission compared
`claim.path == written_path`, so:

- a claim whose path was a directory could only ever match a write to a
  directory, which no filesystem operation produces, so it covered nothing;
- `graft claims` printed `internal/security` exactly as it printed
  `docs/operations/configuration.md`, so a claim that covered nothing looked
  like a claim on a file;
- `graft claim` accepted any string, so the mistake was silent and lasted as
  long as the graft was live. The crew maintained their file list by hand.

Two facts decide what a directory claim should mean. `graft plan` already
expands a directory named in a task to every file under it, so a directory is
already a unit of work in Graft's own vocabulary. And the files that matter
when an agent claims an area — the ones it is about to create — do not exist
yet when the claim is made, so a claim that only covers what exists at claim
time cannot be what anyone meant.

The other report is a different case: a claim on one file never covered a
sibling file, and should not. Two agents editing `configuration.md` and
`limits.md` touch disjoint text; Radar reports an overlap when the edits
actually overlap, and refusing the second file would forbid the parallel work
the whole tool exists for. That expectation is answered by making a
directory claim expressible, not by widening file claims.

## Options considered

**Refuse directory claims loudly and require an explicit prefix syntax.**
Honest, but it breaks the case that works today at the cost of a round trip
for every user, and it contradicts `graft plan`, which already treats a
directory as every file under it.

**Expand a directory claim to the files that exist now, as `graft plan`
does.** It keeps the stored claim model unchanged, and fixes nothing: the
files created later are exactly the ones the field report was about. It also
grows a claim row per file in the tree, which a large directory makes large.

**Store a scope on the claim.** One enum column, one comparison in admission,
and a claim that means what it says whether or not the file exists yet.

## Decision

A claim has a scope:

- `file`: the path itself, or one symbol in it. Unchanged from before, and
  still the default, so every claim recorded by an earlier version keeps
  meaning exactly what it meant.
- `prefix`: every path at or under the claimed directory, including paths
  created after the claim. Component-wise: `internal/security` covers
  `internal/security/limits.md`, and never `internal/security2/limits.md`.

`graft claim <graft> <path>` records a prefix claim when the path ends in `/`
or names a directory in the graft's base commit, and says which it recorded
("claimed internal/security/ (every file under it, including files made
later)"). A symbol claim on a directory is refused with the reason: a
directory claim covers every symbol in it already.

Claiming a directory that would cover another graft's claim is refused and
names the holder; claiming a path under another graft's directory claim is
refused by admission like any other conflict. `graft claims` prints a
directory claim as `internal/security/` with "every file under it", and a file
claim as the bare path, so the two read differently at a glance.

Admission, the integrate check and `graft adopt`'s overlap warning all ask a
claim whether it covers a path rather than whether the strings are equal.
Re-claiming a path that is already claimed only ever widens a file claim to a
prefix claim, never narrows one.

## Consequences

- Schema v14 adds `claims.scope` (`file` or `prefix`, default `file`), and
  `docs/on-disk-format.md` records it as format version 26. A Root written by
  an earlier version keeps every claim as a file claim; a directory claimed
  before this change still covers nothing until it is claimed again, which
  now upgrades it in place.
- A prefix claim blocks writes to files that no one has written yet, which is
  the point, and also means a claim on a large directory (`src/`) is close to
  a global lock for the trees under it. Nothing stops an agent claiming one;
  the claim's own output says exactly what it took.
- A file claim on a directory path — what a directory claim used to be — is
  now visible as a file claim in `graft claims`, and is still dead weight. It
  is not rewritten by the migration, because deciding whether a path was meant
  as a directory requires a tree walk the migration does not have.
