# 0046: Forecast integrate conflicts in memory
Status: accepted
## Context
Radar answers "are two agents editing the same thing" from each graft's
changes against its base: the same path, or the same symbol (ADR 0016).
The conflict level it reports comes from the behaviour checks, which need a
`[radar] test` command, a `graft trust` approval and a scratch checkout per
pair — so "will these land together" was only answerable, cheaply, by
integrating them and watching, and only for pairs that share a path at all.

Andre's field report (CAPY-1, 2026-12-15, four threads on one Root) asks
for a cross-graft conflict forecast over a *set* of grafts before integrate:
"these two will conflict in src/x". Integrate takes an ordered set and
lands it one graft at a time, so the honest answer is a replay in that
order, not a pairwise diff.

## Options considered
1. `graft integrate --dry-run` per graft. Authoritative, but it needs a
   scratch checkout, the test gate and the queue's bookkeeping per graft,
   and it cannot tell a conflict against Root from one against a graft
   that would land first — the queue lands sequentially.
2. A scratch checkout per pair, merging both deltas, as the behaviour
   checks do. Reuses the checkout code but costs a full checkout and file
   writes per pair; for four grafts that is six checkouts to answer one
   question, and the answer is stale as soon as either graft writes.
3. Replay the set in memory: for each graft, in landing order, merge each
   changed path's three versions (the graft's base version, the version the
   replay has so far, the graft's version) with the same
   `graft_integrate::Merger` integrate uses. No checkout, no test command,
   no trust approval, and every row names the pair and the path.
4. `git merge-tree` between grafts' commits. Fast, but it compares commits;
   a graft's work is usually uncommitted, which is exactly the case this is
   for, and it would not follow integrate's line-then-Mergiraf order.

## Decision
Option 3, as `graft radar --forecast [GRAFTS]...`: a flag rather than a
subcommand, because radar is already the conflict view (AGENTS.md §2) and
its rows, JSON, notes and level vocabulary carry the answer unchanged.
`--forecast` is opt-in so plain `graft radar` and `--watch` keep their
cost; a name reading `--integrate` would suggest it lands something.

The replay starts from the target branch's head (`[integrate] branch`,
else the branch Root has checked out), so a graft that Root has moved
under conflicts with `Root (main)` rather than with another graft. A path
is only read from Root when the graft's base is not the target's head, so
the common case reads nothing from the object store. Blame for a conflict
goes to the graft whose own version of the file collides with the later
one, checked by one extra merge only when several grafts wrote the path.

Files come from `graft diff` (the working tree for reflink grafts, the
delta for virtual ones), so a graft with no commits is forecast exactly
like a committed one. Nothing is written outside a scratch directory for
`git merge-file`/Mergiraf, which is removed before the command returns.

## Consequences
Forecasting costs one `git merge-file` per path two grafts really changed,
so it scales with actual overlap rather than repo size: on a 2,000-file,
4-graft Root (Ubuntu 24.04, 4 cores, release build) one conflicting path
takes 0.07 s, the same as plain `graft radar`, and each further conflict
adds about 12 ms — 21 shared paths with 4 grafts (63 rows) take 1.3 s, and
284 entangles changes (213 rows) 4.7 s. A merge tool is spawned per path
because git's is the merge integrate runs; calling them in parallel would
divide that by the machine's cores, and was left out so the replay stays
one readable loop. A forecast cannot predict a test that fails only when
merged (behaviour checks) or a resolution a resolver hook would apply; it
reports the conflicts integrate itself would stop on.
