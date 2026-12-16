# 0058: A landing bay, kept and reset, instead of a scratch checkout per integrate

Status: accepted

## Context

`graft integrate` merges a graft into a checkout of the target's head under
`$GRAFT_HOME/roots/<root-id>/integrate/` rather than into Root's working tree,
because Root's tree is the user's: the test gate has to run on the merged tree
before any ref moves, and a gate may write inside its checkout.

That isolation is what `graft integrate` costs and `git merge --no-ff` does not
pay. On the benchmark's tree-10k fixture the checkout was 249 ms to make,
395 ms to delete, and every full-tree walk afterwards (finding the gate's
writes, committing, fast-forwarding Root) paid for a fresh, racily-clean index
that git rehashed in full. The whole call took 2.61 s against `git merge`'s
0.43 s (bench/results, 2026-12-15): the number one loss on the landing path,
and the operation every agent runs to land work.

ADR 0021 already shares one checkout across a queue run. It did not survive
the end of the run, because a gate had run in it and a gate may leave anything
behind.

## Options considered

- **Keep a checkout per request and delete it.** What Graft did: two full
  tree materialisations per landing, and no reuse of anything git learned
  about the tree. Cost grows with the repository, not with the change.
- **Merge in the object store (`git merge-tree`) and check out only the
  result.** Saves no materialisation when a gate runs, which it usually does:
  the gate needs the whole tree on disk either way.
- **Merge into Root's working tree and restore it on failure.** Zero
  materialisation, but it writes the user's working tree before the gate
  passes, and a killed process leaves it merged. Root's tree not being written
  is a guarantee we keep.
- **Keep one bay per Root, at the target's head, across landings.** A landing
  ends with the bay holding exactly the commit it landed, which is the head
  the next landing starts from.

## Decision

The checkout under `integrate/` is the Root's *landing bay*: one directory,
named `landing-bay`, kept between landings.

A file in its git directory, `GRAFT_BAY`, records the commit it holds and
whether anything ran in it (`clean`/`dirty`). Opening the bay for a head:

- at that head and clean: use it as it is, touching nothing;
- otherwise: `git reset --hard <head>` and, when it is dirty, `git clean
  -xffd` (ignored files too, so a gate never sees what the last one left);
- if it cannot be reset (half-removed, no longer a git directory): delete it
  and make a new one.

A landing leaves the bay clean at the commit it landed when nothing ran in it,
and dirty otherwise; a resolver, a gate or a failed attempt always leaves it
dirty, so the next landing cleans it first. The bay is never removed at the
end of a run: remaking it costs a whole tree.

Everything else the landing does is now proportional to the change rather
than to the tree, which the same PR does in the same spirit:

- the filter round trip (`hash-object` + `cat-file --filters` per file per
  side) runs only for paths with a `filter`, `ident`, `text`, `eol` or
  `working-tree-encoding` attribute, or under `core.autocrlf`: one
  `git check-attr` call decides, and a repository with no such attribute
  spawns nothing;
- the landing's objects are copied into Root's store as the handful of loose
  objects they are, instead of `git push` (receive-pack, pack-objects,
  unpack-objects);
- the commit message's subjects come from the commits' own objects instead of
  `git log`;
- `git add -A` followed by `git diff-index --cached HEAD` finds what changed
  once, instead of `git status` and then `git add -A`;
- the graft's commits are listed once, not twice;
- Radar's pair scan is skipped when fewer than two grafts are live;
- Root's working tree is walked once per request for the
  `--update-checkout` refusal, not twice.

## Consequences

- A Root's first landing pays for the bay (one tree, `graft new`-fast); every
  landing after it pays only for what moved. On tree-10k the landing went from
  2.78 s to 1.52 s on XFS (2.17 s to 1.03 s on ext4), a later landing in
  the same Root takes 0.57 s, and a queue of four committed grafts went
  3.95 s to 2.74 s (bench/results/linux-x86_64-xfs-2026-12-16/integrate.md).
- `$GRAFT_HOME` keeps one extra checkout per Root between landings: the size of
  the working tree, unshared blocks only where the backend reflinks, and shared
  blocks otherwise. `graft prune` does not remove it; it is inside
  `roots/<root-id>/integrate/` and is recreated if deleted.
- The bay is per Root and guarded by `integrate.lock`, so two landings in one
  Root never share it concurrently.
- A gate that leaves a process running in the bay can still hold files open
  when the next landing resets it; the reset then fails loudly rather than
  merging into a busy tree.
- Format version 22 records the bay and its state file (additive: an older
  binary sees an extra directory under `integrate/` and ignores it).
