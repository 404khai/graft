# 0057: A landed graft is not a workspace
Status: accepted

## Context

Integrate leaves a graft's mount in place and moves the record to
`Integrated`. Everything that describes a graft read that record well
enough to print `integrated` in a table, but the commands that hand out a
working tree did not consult it:

- `graft path NAME` printed the mount's path and exited 0, so
  `cd "$(graft path NAME)"` dropped an agent into a checkout whose changes
  are never integrated again. The agent worked, committed and reported
  success, and nothing landed (CAPY-54 field report, pain 3).
- `graft status NAME` printed a header with `(integrated)` and then a live
  report: HEAD ahead of base, committed and uncommitted counts, "working
  tree clean". Read the way an agent reads it, a landed graft looked live.
- `graft run` and `graft exec` refused a landed graft, but the refusal named
  no way on, so the operator had to know that `graft reopen` exists
  (ADR 0052).

Radar had the matching gap from the other side: it answered "do these two
overlap" and never "what is this one doing", so a scan could only confirm
that grafts were disjoint, not what any of them would land.

## Options considered

- **Mark the path but still print it** (`landed: <path>`): a `cd` into it
  still succeeds when the caller ignores stderr, and scripts parse stdout,
  so the trap survives in exactly the flows that made it a problem.
- **Print the path with a warning and exit non-zero**: command substitution
  discards the exit status, so `cd "$(graft path NAME)"` would still enter
  the stale tree and only a human reading the warning would notice.
- **Refuse and name the way on** (chosen): nothing on stdout, non-zero exit,
  and an error that says where the graft landed and that `graft reopen`
  continues it.
- **A second vocabulary for the state** ("landed" as a state name next to
  `integrated`): two words for one fact in `ls --json`, `queue` and the
  database. Rejected; `integrated` stays the state, and prose may call it
  landed.

## Decision

- `graft path` (`graft_path` over MCP) refuses a landed graft with code
  `graft_not_live`. Its message names
  the branch and commit from the newest landed request in the integrate
  queue and points at `graft reopen NAME`, or `graft prune NAME` to remove
  it. `graft run` and `graft exec` refuse the same way and share that
  wording.
- `graft status NAME` reports a landed graft as landed: where and when it
  landed, that it is not live, how to continue, and what its delta landed
  (changes against its recorded base, since `base` itself has moved to the
  commit that landed it). Uncommitted edits left in the stale tree are
  counted and labelled as not part of what landed. `status --json` gains a
  `landed: {target, commit, at}` object; `state` keeps its `integrated`
  value, the same word `graft ls --json` reports.
- `graft radar` gains `work`: one line per live graft with the number of
  paths it changes and the paths themselves, bounded to five paths in the
  text report (`--paths`/`--verbose` lists them all). Overlaps, their
  ordering, and every JSON key radar already had are unchanged; the JSON
  report always carries every path, since a machine consumer can filter but
  cannot recover a path that was summarised away.

## Consequences

- The failure `cd "$(graft path NAME)"` now fails loudly, with the graft
  named and the next step in the message, instead of succeeding quietly.
- A caller that wanted the stale mount's path (to salvage edits before
  pruning, say) reads it from `graft ls`, which still shows the path of an
  integrated graft with `stale` and `state` alongside.
- `graft status` no longer prints live counters for a landed graft, so the
  lines an operator sees for it are the ones that are true of it.
- Radar's text report grows one table; its cost is unchanged, because the
  scan already listed each live graft's changed paths to find overlaps.
- `graft path` still answers for a `created` graft, whose directory a
  caller may already use as a plain path: it is not a mount that once held
  integrated work. `pruned` grafts are refused as unknown names.
