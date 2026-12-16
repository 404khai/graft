# 0073: One repository, one Root
Status: accepted

## Context

A field report (Astrix, `404khai/astrid`, macOS APFS, graft 0.2.1) registered a
Root from a `git worktree` checkout of a repository that was already a Root.
Graft accepted it as a second Root — a different id, a different database —
without a word. Two Roots for one repository cannot integrate each other's
deltas, keep the repository's files on disk twice, and the only way back was
`rm -rf "$GRAFT_HOME/roots/<id>"`, by hand, inside graft's own directory.

ADR 0002 derives a Root's id from the canonical path of its working tree plus
its first commit, so a checkout of the same repository at another path derives
another id. ADR 0051 (adopt) then made lookup resolve a repository to the Root
whose git common directory it shares, so on current `main` the reported case
no longer reproduces: `graft init` in a worktree of a registered repository
prints "is part of Root <id>". Two things are still missing, and both are what
the report actually asks for:

1. **A second Root is still reachable.** A Root registered from inside a
   worktree, or from a checkout that is then moved or removed, leaves a
   record whose path no longer holds the repository. Registering the
   repository again elsewhere passes the common-directory lookup (the old
   path cannot be opened, so it is skipped) and creates a second Root. Nothing
   tells the user they have two.
2. **No supported way out.** Deleting `roots/<id>` by hand is the failure
   mode: it is not a command, it appears in no documentation, and it is easy
   to delete the Root that is in use.

Changing Root ids — keying them on the git common directory instead of the
path — would make the ambiguity impossible, but it is an on-disk format change
that renames every Root directory and strands every existing graft (AGENTS.md
§3.8). ADR 0051 already gets the same result at lookup time, where it costs
nothing.

## Options considered

1. **Derive `RootId` from the git common directory and the first commit.**
   Removes the ambiguity at its root. Every id changes, so the next `graft`
   version sees no Roots and no grafts at an existing `$GRAFT_HOME`; a shared
   clone of a repository (`git clone --shared`) also points at one common
   directory and would be folded into the Root it was cloned from, though it
   is a repository of its own with branches that may diverge.
2. **Refuse to register a repository that is a checkout of an existing Root.**
   Already the behaviour (ADR 0051) and the right one, since the existing Root
   is what the user wants to work in.
3. **Keep identity as it is; name every Root that is the same repository, and
   add `graft forget`.** No format change, no id change, works for Roots that
   already exist. A stale record is a fact that can be reported exactly: it
   either shares `repo`'s common directory, or its path is gone and it shares
   `repo`'s first commit.

## Decision

Take option 3.

- `registry::second_roots` returns the Roots, other than the one in use, that
  are the same repository: those whose path is a checkout with the same git
  common directory, and those whose path no longer holds the repository while
  sharing the first commit (the record a removed or moved checkout left
  behind). A clone with its own common directory is not one of them.
- `graft root` prints the repository's git common directory as `repository`,
  so two Roots for one repository show the same line, and `--json` adds
  `repository` and `second_roots: [{root, path, path_state, why}]`. Both
  `graft root` and `graft ls` warn when `second_roots` is not empty, naming
  the command that removes one. `graft ls --json` and `graft status --json`
  carry `root_id` and `second_roots`.
- `graft init` warns when the registration it just created has a
  `second_roots` entry, which is the case a registration causes.
- `graft forget [<id>|--path P]` removes a Root's directory under
  `$GRAFT_HOME` — database, blobs, layers, mounts — and touches no file
  outside it. It refuses while the Root holds a graft that is not pruned
  (code `root_holds_grafts`), because proving a graft's work is landed or
  empty is `graft prune`'s check (ADR 0060), including a landed graft's stale
  tree, an adopted graft's directory and work saved on a branch; repeating it
  in a second command is how the two drift apart. Its output says what it
  removed, how much space that freed, and what it left (the repository and
  every file in it, and the command that registers it again).
- `graft_forget` is the same over MCP.

## Consequences

No on-disk change: the format stays 22, and no Root id moves.

The ambiguity a *clone* creates stays: a clone of a repository is a repository,
with its own branches, and grafting it on its own Root is correct. What
becomes explicit is the case the report hit — one repository, two Roots.

A `graft init` that leaves a stale Root behind is now noisy on purpose: the
warning names the old Root and `graft forget`. A user who registers a
repository from a checkout that a script later deletes will see it once per
registration, not on every command (`graft root` and `graft ls` repeat it,
where a person looks).

`graft forget` cannot be undone by another command, and it does not need to
be: nothing of the user's is in the Root's directory. Re-registering writes a
new Root with a new id, so grafts made under the forgotten one are not
recovered — which is why forgetting a Root that still holds grafts is refused
rather than confirmed.

## Not in this PR

`graft forget` edits no ref in the repository, and normally there is nothing to
edit: it refuses until every graft is pruned, and `graft prune` deletes the
graft's `refs/graft/<graft-id>` pin and, through `unregister`, its
`refs/heads/graft-live/<name>/live` branch (measured: after `graft prune a`,
`git for-each-ref` lists only the repository's own branches). Two interrupted
paths can leave one behind, and forget does not look for them: a prune killed
after it marks the row pruned but before it unpins, and an integrate killed
while holding a transient `refs/graft/integrating/<graft-id>`. Tracked as
KHA-10, together with the question of whether forget should refuse, warn, or
clean when it finds one.
