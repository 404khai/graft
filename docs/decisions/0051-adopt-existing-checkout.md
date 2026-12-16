# 0051: Adopt an existing directory as a graft
Status: accepted
## Context
Agents often make their workspace before graft sees it: `git worktree add`
by hand, a checkout of Root made with git, a `cp -a` of one, or a directory
an agent has been writing into all along. Those workspaces are invisible to
`graft status`, `diff`, `radar`, `rebase` and `integrate`, so their work
either lands by copying files into a fresh graft or not at all, and Radar
cannot warn that two agents are editing the same file.

A graft's working tree has always been
`$GRAFT_HOME/roots/<root-id>/mounts/<name>`, derived from its name. Adopting
means the tree is somewhere else, chosen by the user.
## Options considered
1. **Symlink `mounts/<name>` at the adopted directory.** No schema change,
   and every existing path lookup works. Rejected: `prune` and `fsck` walk
   paths that are now symlinks into a user's directory, `locate`
   canonicalises the symlink away so commands run inside the directory no
   longer know which graft they are in, and `graft path` would print graft's
   internal path rather than the one the user gave.
2. **Move the directory into `mounts/<name>`.** Everything works unchanged,
   but it breaks every editor, shell and agent process that already holds
   the old path, which is the situation adopt exists for.
3. **Record the directory on the graft record.** One nullable column, one
   resolver in the CLI, and each command can say exactly what it does with a
   directory graft does not own.
## Decision
Record the working tree on the graft: schema v11 adds `grafts.workdir`
(BLOB, NULL for a graft graft created). `graft adopt <path>` records a graft
in state `live` with that directory; `Ctx::dir(record)` resolves every
command's working tree to the recorded directory, falling back to the
mounts path. `graft prune` forgets the record and leaves the directory.

Adopt accepts a directory whose git repository reads Root's object store —
a linked worktree of Root, or a graft's own repository (its
`objects/info/alternates` names Root's) — and a directory with no
repository, for which `attach_worktree` writes a graft repository (the base
commit, sharing Root's objects, its index built from the base tree) and
touches no file. `locate` learns to find a Root from a linked worktree of it
(by comparing git common directories) and from inside an adopted directory,
so commands run in the directory act on its graft.

The base commit is the newest commit the checkout's HEAD shares with any ref
but its own branch: a worktree forked from `land` measures its changes
against `land`'s tip, and a checkout with no changes of its own measures
against itself. `--from` overrides it. A directory with no repository gets
Root's HEAD.

Refused, because the record would be wrong or the files ambiguous: Root
itself, anything inside Root's working tree or `$GRAFT_HOME`, a directory
that is itself inside another repository (adopt the whole checkout), a
directory that nests with a live graft's, an existing graft name, and a
repository unrelated to Root (its commits cannot be replayed, so
`graft integrate` could never land them). A live graft's claims on files the
adopted tree changes are reported as a warning.
## Consequences
The on-disk format gains format 21 / schema v11; older binaries refuse the
newer schema as usual, and the column is additive for this one.

An adopted graft is not graft's to delete: `prune` removes the record, the
pin and any staging, and says the directory was left in place. A `.git`
written by adopt stays too, so the directory remains a normal checkout.

`graft run` confines writes to the graft's directory. A worktree of Root
keeps its git metadata in Root's `.git/worktrees/<id>/`, so commits made
inside a confined `graft run` fail; `graft exec`, a plain shell, or the
graft's own repository (adopted copies) work. Documented rather than fixed:
granting a confined process the shared object store is a larger decision
than adoption needs.

Adopting is a one-way door in the sense that nothing records what the
directory was before; there is nothing to restore, since adopt never changes
its files.
