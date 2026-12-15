# 0045: Machine-readable graft state in `graft ls --json`

Status: accepted

## Context

An orchestration agent has to poll a Root it does not own: which grafts
exist, where each is, what it has committed, and whether it can still be
read. `graft ls --json` already returned name, base, recorded_base, state,
backend, path, changed (file count), disk_bytes, note and git_worktree, but
nothing told an agent where a graft's HEAD is, how far ahead of its base it
is, or whether its files are reachable at all. A reflink graft whose working
tree was deleted still reported `"state": "live"`; the only hint was the
free-text `note` ("missing", "creating", "unmounted", or an error message),
which is prose meant for people. Getting commits ahead meant running `graft
status --json` per graft, which also diffs every changed file.

## Options considered

- Leave list as it was and have agents run `graft status --json`, joining
  the two surfaces.
- Add a separate `graft ls --json --verbose`.
- Add one `readiness` enum (`ready` / `creating` / `unmounted` / `missing`)
  and no booleans.
- Extend the existing per-graft object with the missing facts.

## Decision

Extend the object `graft ls --json` already returns; no new flag, no second
schema to keep in step. Each graft gains:

- `branch`: HEAD's branch as git names it (`graft/<name>`), `null` when
  HEAD is detached.
- `head`: the commit HEAD resolves to, `null` when its branch is unborn.
- `ahead`, `ahead_of_recorded`: commits in HEAD's ancestry since the
  effective base and since the recorded base, the same counts `graft
  status` prints (ADR 0040).
- `published_on`: the ref that published the effective base, when it is not
  the recorded base.
- `stale`: `true` when the record says `live` or `integrated` but the
  graft's files are unreachable now, with the reason in `note`. For a
  reflink graft that is a missing working tree; for a virtual graft, not
  being in graftd's mount list. `created` (still being made) and `pruned`
  (terminal) are never stale.

All of it is derived from the store, one directory check and one git HEAD
read per graft, so list stays cheap; `disk_bytes` remains the only field
that walks files. Field names match `graft status --json` where the fact is
the same, so an agent can read one shape. `stale` is a boolean rather than
an enum so that it composes with `state` (which already has the lifecycle
vocabulary) instead of inventing a second one.

Per-graft reflink-versus-copy is not reported: neither the store nor the
on-disk format records what a graft's copy actually did, and adding a column
would change the format version. `disk_bytes` (unshared blocks) and `graft
doctor`'s filesystem reflink check answer the same question honestly.

## Consequences

Additive JSON only: existing consumers keep working and the human table is
unchanged. `graft_list` over MCP gains the same fields, since it runs `graft
ls --json`. An unmounted virtual graft has `branch`, `head` and `ahead` null
rather than guessed, and reading it may warn that graftd is unreachable.
List now reads each graft's git HEAD, so it does the same ancestry walk
`graft status` does (bounded by the commits ahead), and `graft ls --json`
becomes the surface agents poll instead of the table.
