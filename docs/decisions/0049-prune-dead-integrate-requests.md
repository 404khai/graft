# 0049: Prune dead integrate requests
Status: accepted

## Context

Every `graft integrate` appends a row to the queue and stops it in a
terminal state: `landed`, `checked`, `conflict` or `failed`. `graft queue`
shows them and there was no way to remove one. A `conflict` or `failed`
row whose graft was later pruned, or which the operator gave up on,
therefore stayed in every `graft queue` listing forever (field report
CAPY-1, 2026-12-15: rows 82, 83 and 84).

`graft integrate` only ever picks up the oldest `queued` request for a
graft that exists and is `Live`; anything else is dead weight.

## Options considered

- A. Delete rows when the graft is pruned. Cheap, but loses the record of
  what happened for the landings that did succeed, and the graft's row can
  reappear (a name can be reused by a new graft).
- B. A retention window: drop rows older than N days. Time is not evidence
  that a request is dead; a long-running conflict is still real.
- C. `graft queue --prune`: remove only the requests that provably cannot
  run again — the ones whose graft no longer exists, or whose graft is no
  longer `Live` — listing them first. `--all` additionally clears landed
  history; `--dry-run` lists and removes nothing.

## Decision

C. A request is dead when its state is not `landed`/`checked` and
`store.graft_by_id` no longer finds its graft, or finds a graft that is not
`Live` (a non-live graft is refused by `graft integrate`, so nothing will
ever pick the request up). Everything else — including a `failed` or
`conflict` request for a live graft — is kept, because it can still run
once the cause is fixed.

`graft queue --prune` prints the rows it removes with the reason, then
deletes them; `--dry-run` prints the same list and deletes nothing;
`--all` removes every request, landed ones included, since a queue with a
long history is the other half of the complaint.

## Consequences

- `graft queue` stays readable without deleting history by accident; a
  request is only pruned once it cannot mean anything.
- Landed rows accumulate until `--all` is given. A future retention policy
  can replace `--all` without changing the dead-request rule.
