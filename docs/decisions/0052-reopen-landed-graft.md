# 0052: Reopen a landed graft
Status: accepted
## Context
`graft integrate` marks a graft `integrated` and refuses to land it again.
That is right for a finished task and wrong for a review round: a reviewer
asks for a fix, the agent's changes are still in the graft's directory, and
the only supported path is `graft new` plus copying files, which loses the
graft's history, its name and its Radar identity.

Integrating an integrated graft unchanged is not the answer. The graft's
delta is still measured from its old base and still holds the changes that
landed; re-applying them onto a target that has since moved is exactly how
a materialised branch silently reverts work another graft landed (field
report, item 6). Re-applying a landed range must never be the default.
## Options considered
1. **Let `graft integrate` accept an integrated graft and re-apply
   everything.** One command, no new state; risks silently reverting newer
   work, and duplicates the landed range in history.
2. **Move the base automatically on the next integrate.** Correct when the
   range landed on the target, wrong when the graft landed on a branch of
   its own (the range is not in the target, so dropping it loses the work),
   and it makes the transition invisible in `graft ls`.
3. **An explicit `graft reopen` that does the move and says what the
   landed range becomes.** One extra command in the review path, and the
   two cases are distinguishable and stated.
## Decision
`graft reopen <name>` returns an `integrated` graft to `live` and moves it
onto the branch it landed on, with `graft rebase`'s machinery (base, pin and
merged working tree), so its next delta is only what changed since. The
branch is the one the graft's last landed queue request names; `--onto`
overrides it.

The already-landed range is treated differently depending on where it is:

- **The landed commit is in the target's history** (it was merged). The
  rebase puts the base at the target's current head, past the landed range,
  so the range is history and only post-landing changes are the next delta.
- **The landed commit is not in the target's history** (the graft landed on
  its own branch, `branch` or `push` mode). The base stays behind that
  range, so the whole range is still the graft's delta and the next
  integrate rebuilds `graft/<name>` from the target with the fixes included
  — nothing is dropped and no PR history is invented.

The target branch is read as Root has it. A landing that happened somewhere
else first (a PR merged on the remote) needs a fetch into Root before
reopening, or the landed range is treated as still unmerged.

Reopening a live graft is refused (it is already open); a graft that never
landed has no landed request to reopen from and says so. An interrupted
prune is the only state in which a `pruned` record is still visible, and it
points at `graft adopt` for a directory that still exists.

Landing again creates a new queue request, so `graft queue` keeps every
round of a graft's life, and `graft ls` shows `live` between rounds.
## Consequences
No format change: the queue rows already record the landed target and
commit, and reopening only changes `grafts.base_commit` and the state.

Integrating a reopened graft with no new changes fails with "nothing to
integrate: no changes since base", which is the truth and costs nothing.

The review path is `graft reopen`, edit, `graft integrate`. Clients that
prefer a single command can run the two in sequence; MCP exposes both as
`graft_reopen` and `graft_integrate`.
