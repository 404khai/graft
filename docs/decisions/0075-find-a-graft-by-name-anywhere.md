# 0075: Find a graft by name anywhere
Status: accepted

## Context

A field report (Astrix, `404khai/astrid`, macOS APFS, graft 0.3.0) runs graft
from helper scripts kept in `~/.capy/work/`, outside any repository. Those
scripts called `graft path <name>` to get a graft's directory and failed with
`not a git repository: …`, even though the lookup is answered from the
registry under `$GRAFT_HOME`, not from the repository. The same command from
inside an unrelated repository, or from a directory that is not below the
Root's path, failed with `is not registered as a Root`.

The restriction was incidental. `registry::locate` answers "which Root is
this directory in", and every name-addressed command used it first. A name is
unique per Root, not across the registry, so a lookup that leaves the
directory has one real question to answer: what to do when more than one Root
uses the name.

## Options considered

1. **Keep the directory requirement and tell scripts to `cd` into a Root.**
   No code, but it puts `--root` or a `cd` into every helper script, and the
   error stays misleading: nothing about the lookup needs a repository.
2. **Resolve names against the whole registry, and pick the most recently
   registered Root on a tie.** Never fails, but silently inspects or prunes a
   graft in a Root the caller did not mean. `graft prune` deletes files, so a
   guess is not acceptable.
3. **Resolve in the directory's Root first, then the registry; refuse a name
   two Roots use.** The directory keeps its meaning, the script gets an
   answer, and the ambiguous case names both Roots and the flag that settles
   it.

## Decision

Take option 3. `graft path`, `graft status`, `graft diff` and `graft prune`
(and `graft run`, which needs a graft's directory for the same reason) look
the name up in the Root the current directory is in, and when that Root has
no such graft, in every registered Root:

- exactly one Root has the name: it is used, silently, wherever the command
  ran from;
- several do: the command fails with code `ambiguous_graft`, naming each
  Root, and `graft --root <path>` picks one;
- none does: with at least one registered Root the error is `no graft named
  <name>; see graft ls`; with an empty registry it stays the directory's own
  error (`not a git repository: …`, or `is not registered as a Root`), which
  says what to do next.

`graft prune` also uses the registry-wide lookup for the record an
interrupted prune leaves marked, preferring this directory's Root, so a
retried prune finishes wherever it is run from.

Commands that act on a Root rather than a graft (`graft integrate`,
`graft land`, `graft radar`, `graft rings`, `graft materialize`, `graft plan`)
keep requiring a Root: their state is the Root's queue, claims and branches,
and resolving them from another repository would act on a Root the caller
cannot see. `graft exec` and `graft env` likewise still describe the Root
they are run in.

## Consequences

- A helper script outside every repository can call `graft path <name>`, and
  the same is true of `status`, `diff`, `prune` and `run`.
- A name used in two Roots is refused instead of guessed, and the message
  names `--root`, so the fix is discoverable from the failure.
- The registry is scanned on the fallback path only: the common case stays
  one `locate`.
- Graft names are still per Root. Making them globally unique was rejected
  here because an existing `$GRAFT_HOME` may already hold two Roots that use
  one name, and a rejection cannot be retrofitted without breaking them.
