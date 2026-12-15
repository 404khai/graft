# 0048: Integrate reports only real conflicts, and warns before it drops newer shared changes
Status: accepted
## Context
Two integrate reports from Andre's second field report (CAPY-1, 2026-12-15,
~25 crew threads on one Root, 40+ integrations a day):

1. `integrate` printed
   `game/tests/smoke_test.gd: line merge conflicts (Mergiraf is not installed)`
   for a file that a plain `git merge` of the graft resolved with no
   conflict. Reproduced on main 83a3b48: the graft had a `wip:` commit and a
   later commit that settled the same line the way the target had. Replaying
   those commits one at a time conflicts on the `wip:` state; the graft's
   change as a whole does not. `--squash` landed the same graft with no
   conflict. The reason string also named a missing Mergiraf, so a reader
   could only conclude the conflict existed because the tool was absent.

2. A materialised branch landing on a moved Root silently reverted newer
   shared files the branch also touched; they lost a test-harness fix. The
   merge that does it — a resolver keeping the graft's side, or a structural
   merge picking one subtree — leaves nothing behind to say the target's
   newer lines went away.

## Options considered
For the false conflict:

1. Keep per-commit replay conflicts as they are. Cheapest, but the report is
   false, and it stops a landing that git itself would make.
2. Always replay the graft's change as one commit. Never false, but it
   discards the history of every graft with more than one commit.
3. Replay history, and when a commit conflicts, decide from the graft's
   whole change: if it merges cleanly onto the target, land it as one commit
   and say why; if a resolver is configured and the whole change still
   conflicts, let the resolver settle the commit and keep the history.
   Only the remaining case — a real conflict and nothing to settle it —
   stops the entry, with the conflict of the whole change. Chosen.

For the reason string:

1. Name Mergiraf's absence in the reason (status quo). Reads as the cause of
   a conflict that predates it.
2. State the merge steps that ran, and add one note about Mergiraf being
   absent, separately, only when it truly is. Chosen. `git merge-file`
   failing is what leaves a conflict; Mergiraf is a tool that may resolve
   it, not a reason it exists.

For the stale branch:

1. Refuse to land when the target advanced a path the graft changes. Blocks
   exactly the landing this person does 40 times a day, and most of those
   merges keep the target's changes.
2. Change the merge result, e.g. keep "ours" for such paths. Silently
   discards the graft's work instead.
3. Warn, naming the paths, and change nothing else. Chosen: the merge is
   already a three-way merge, and where it keeps the target's lines there is
   nothing to say.

## Decision
- A conflict reason names the steps that were tried. The Mergiraf hint is a
  separate note in the conflict output, printed only when Mergiraf is not
  installed (`$GRAFT_MERGIRAF` or `PATH`), and never as part of a reason.
- When replaying the graft's commits one at a time conflicts, integrate
  asks whether the graft's change as a whole merges cleanly onto the target
  (the same in-memory merge `graft rebase` and `radar --forecast` use). If
  it does, the changes land as one commit, and the output says the history
  replay conflicted. If it does not and a `resolver` is configured, the
  resolver settles the commit and history is preserved as before. Otherwise
  the entry stops on the conflict of the whole change.
- At integrate time, for each incoming path the target advanced since the
  graft's base, the final landed content (after any resolver) is compared
  with the target's: if lines the target added are gone, lines it removed
  came back, or a file it deleted survived, the landing dropped newer shared
  changes. One warning names the graft, the paths, the target and the base,
  on stderr and in the queue record. The merge result and the exit status do
  not change.

## Consequences
- Grafts whose intermediate commits conflict but whose change is clean land
  without `--squash`, as one commit; the count is in the output and the
  original subjects stay in the commit message.
- With a resolver configured, a graft that conflicts only in history keeps
  its commits, as before.
- Conflicts keep their path detail and now distinguish "the line merge
  could not resolve it" from "neither the line merge nor Mergiraf could".
  Nothing claims a tool is missing when it is installed, and a language
  Mergiraf cannot parse (GDScript, say) no longer drags Mergiraf into the
  message.
- The loss warning costs one read of each incoming path's landed content and
  a line-multiset comparison against the target's version; it is quiet when
  the merge keeps the target's lines, which is the common case.
- A resolver that drops newer shared changes is now reported, not silent. It
  is still the resolver's decision what lands.
