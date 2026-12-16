# 0071: Reuse the bay a landing left behind

Status: accepted

## Context

The landing bay is the one checkout under `integrate/` that a landing merges
into, tests in and commits from. ADR 0063 keeps it between landings, because
making one costs a whole tree (230 ms to reflink 10 000 files on eight threads)
and throwing one away costs more than that again (`rm -rf` of the same tree
measured 430 ms).

That reuse only ever worked for a bay in which nothing had run: a landing with
a test gate — which is every landing in a repository that configures one — wrote
the bay's state file as `dirty` at the base commit, even after the gate's writes
had landed and Root's branch had moved to the very commit the bay's HEAD now
pointed at. So the next landing reset the checkout it had just built: 332-682 ms
of `git reset --hard` on the 10 000-file fixture, on every landing after the
first in a Root.

## Options considered

1. Keep resetting. Correct, and the measured cost of the thing being reset.
2. Remake the bay instead of resetting it. Measured slower: `rm -rf` of the tree
   is 430 ms and a fresh checkout 230 ms against a reset of 332-682 ms, and it
   throws away the block sharing the reset preserves.
3. Note in the state file the commit the bay actually holds, and what a gate may
   have left behind, so a bay that landed can be used again.

## Decision

Option 3. A successful landing records the commit it landed (`GRAFT_BAY`'s first
line) and a second line that is one of:

- `clean`: nothing ran in the bay since that commit;
- `leftover`: a gate or resolver ran, so untracked or ignored files it created
  may still be there, and `git clean -xffdq` removes them before the next gate;
- `dirty`: a failed attempt left it mid-flight, so it is reset before use.

Reuse requires the recorded commit to be the head the next landing targets, and
never crosses the `dirty` state. The tree is exactly the landed commit because a
landing commits every path the gate wrote (gate writes land, `docs/blueprint.md`);
what it does not commit is the untracked and ignored output a gate leaves, which
is what `leftover` is for.

## Consequences

- A second landing into the same Root costs 602-810 ms against 1 053-1 343 ms
  before: median 695 ms against 1 202 ms over seven alternating rounds, with no
  overlap between the two sets of runs.
- The first landing into a Root is unchanged: there is nothing to warm.
- `git clean -xffdq` costs 17-22 ms when the gate left nothing, and removes what
  it did leave, which the gate in `tests/e2e/integrate.rs` checks by failing if
  the previous run's file is still present.
- The state file gains a third value; `docs/on-disk-format.md` documents it.
