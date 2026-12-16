# 0060: Prune refuses work it would discard, a landed graft's tree included

Status: accepted

## Context

`graft prune` refuses to remove a graft whose working tree holds work that is
in no commit: uncommitted changes, or commits Root does not have. The check
skipped a graft whose state was `integrated`, on the reasoning that a landed
graft's changes are in Root already.

They are, but its working tree is not. `graft integrate`, `graft land` and
`graft reopen` all leave the graft's directory where it was, and nothing done
there is integrated again (ADR 0057). An agent that keeps writing in that
stale tree — the exact case that produced GRAF-26 — leaves files that are
only in that tree:

- a reflink graft's tree is the only copy; there is no blob store behind it;
- a virtual graft's delta and blobs are dropped with it;
- an adopted graft's files stay, because prune only forgets the record
  (ADR 0051), but the work leaves the queue, radar and landing behind.

`graft prune` removed all of it and exited 0, and `graft status` had no
surface that made the choice visible.

## Options considered

1. **Leave it: pruning a landed graft is cleanup.** Wrong. The tree is not a
   cache; it holds writes nothing else has.
2. **Warn on stderr and prune anyway.** A warning under `graft prune` is read
   after the deletion, not before, and an agent driving `graft mcp` has no
   human to read it.
3. **Refuse on every landed graft.** Too blunt: a landed graft whose tree
   holds only what landed is the ordinary end of a graft, and refusing it
   would break the flow `integrate` → `prune` and `land` → `prune`.
4. **Refuse when the tree holds work beyond the landed commit, and name the
   way to keep it.** Chosen.
5. **A separate command for the override.** `prune` already has `--force`
   for exactly this decision; a new command would split one question across
   two surfaces.

## Decision

- `graft prune` refuses any graft that is not already pruned and whose
  working tree holds work in no commit, whatever its state:
  - live and created grafts, as before: uncommitted changes, or commits Root
    does not have;
  - landed grafts: files whose content the landed commit does not have (the
    ones `graft integrate` committed into the landing are not a loss), and
    commits made on top of the landed commit when the landed commit is in
    HEAD's history. A landing that merged into a target that had moved leaves
    the graft on its own commit, which Root never took; that is not a loss,
    and such a graft is not refused for it;
  - adopted grafts: the same work, named as what graft would forget, since
    their directory is never removed.
- The refusal names the files, says what would happen to them, and gives the
  way to keep the work (`graft reopen` then `graft land`, or `graft
  integrate`), so it can be acted on without reading the source. It keeps the
  `work_would_be_lost` code.
- `--discard` is a visible alias of `--force` on `graft prune`, so the
  override says what it does. Nothing else about `--force` changes.
- Work that is already safe on a branch still does not block a prune: the
  `saved_on` check runs for landed grafts too.
- A virtual graft is measured against the commit it landed rather than its
  recorded base, so what landed is not mistaken for work in its delta.

No other destructive path changed. `graft land --prune` and `graft integrate
--prune` still prune without asking, because they land the work first: the
integrate commits the graft's uncommitted changes into the landing before it
prunes. `graft queue --prune` removes queue rows, never work. `graft prune`
on a graft whose directory is already gone cannot check the tree and keeps
the work on the graft's branch in Root (`BranchPolicy::KeepIfUnique`) unless
`--force` says otherwise.

## Consequences

- Pruning a landed graft with edits left in its stale tree now fails with
  `work_would_be_lost`; scripts and agents that pruned one must pass
  `--force` (or `--discard`) to keep the old behaviour.
- A landed graft whose tree holds only what landed prunes exactly as before.
- A commit made in a landed tree whose landing merged is not detected: the
  graft's own commit and the commit that landed are different objects, and
  Root never took the former, so no safe test tells them apart. `graft
  status` reports the graft as landed either way; `--discard` is required
  when the files differ from the landed commit, which is what an agent's
  edits produce.
- Reopening a landed graft and pruning it is refused until the work lands
  again: `reopen` makes the graft live, and the live rule already covered
  it. This ADR makes that a tested guarantee rather than a side effect.
