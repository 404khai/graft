# 0048: A change wins over a deletion, and deletions drop their sidecars
Status: accepted
## Context

Integrate and rebase merge each changed file from three versions: the
graft's base, Root's current version and the graft's. A file that one side
deleted and the other changed was a conflict that stopped the landing with
no way forward through graft: the resolver hook saw no marker file to fix
(one side has no contents), and `graft queue` said only "changed in Root,
deleted in the graft". Andre's field report (CAPY-1, 2026-12-15, Sector 44:
~25 threads on one Root, 40+ landings a day) names this as pain 8: a graft
that deletes files another thread later changed or re-added could only be
landed by hand-copying those files from Root into the graft and
re-integrating. Pain 9 is the same deletion from the other side: deleting
`game/foo.gd` leaves `game/foo.gd.uid` behind, a tracked file whose name
still points at a script that is gone, and both rebase and integrate left
it there.

Reproduced on 0.2.1 (main 83a3b48) with two grafts on one Root: a graft
that deleted `f.txt` after another had changed it stopped as
`conflict`, and a graft that deleted `game/foo.gd` landed a tree that no
longer had the script but still had its `.uid`.

## Options considered

1. **Keep the conflict and explain it better.** Name both sides, list the
   choices, and let a person fix it in the graft. Honest, but the work is
   the same hand-copying Andre does today, once per landing, and the queue
   holds a request nobody can act on through graft.
2. **Deletion always wins.** Cheap, but it silently throws away another
   thread's content, which is the failure mode that makes people stop
   trusting a merge queue.
3. **The change wins, always, in both directions.** A file the graft
   deleted but Root changed lands with Root's version; a file Root deleted
   but the graft changed lands with the graft's version. Nothing is lost
   that git cannot restore: the surviving file is in the landing commit,
   and a deletion can be repeated in one more graft.
4. **The change wins only for `--onto` landings, and only when the
   surviving side changed the content rather than its mode.** Needs a
   CLI flag to opt out per call and splits one rule into two; the mode case
   is rare enough that a note in the output is enough.

## Decision

Option 3. `graft_integrate::Merger::merge` returns `Merged::Kept` when one
side deleted a file and the other changed it, carrying the surviving
contents and the side that deleted it (`DeletedIn::Graft` or
`DeletedIn::Root`). The merge only reaches that case when the surviving
side really changed the file: a deletion against an untouched file, or a
deletion both sides agree on, already takes the deletion.

Both directions are resolved the same way because the argument is the
same: a deletion is recoverable in one more graft, and lost text is not.
Root's tree is the sum of what has landed, so keeping Root's version keeps
the sum; a resurrected file is visible in the landing's output and in
`git log`. The `[integrate] test` gate runs after the resolution, so a
combination that does not build stops the landing as any other broken
merge does.

Landings and rebases say so rather than resolving quietly. Integrate
prints, and the queue keeps:

```
kept f.txt: deleted in the graft, changed in Root; the graft's deletion did not land
note: a change wins over a deletion; to remove a file another thread changed, delete it in a graft based on the newer target
```

`graft rebase` lists the same decisions under "Kept (a change wins over a
deletion)", and `graft radar --forecast` reports them as notes instead of
conflicts: they are no longer something a person has to settle.

For pain 9, a *sidecar* is a file named after a deleted file: the same
directory, the deleted path's name plus `.`. Deleting `game/foo.gd` leaves
`game/foo.gd.uid` (Godot), `game/foo.gd.import.orig` and anything else
built that way, and no rule specific to Godot is needed to see it.
Integrate and rebase drop those files with the deletion, so the landed tree
holds no tracked file whose sibling is gone, and list what they dropped:

```
sidecar dropped with game/foo.gd: game/foo.gd.uid
```

The rule is deliberately narrow: a file the change set itself touched
(modified, added or deleted) is never a sidecar, a directory is never one,
and a rebase drops only files the tree's git index tracks, never an
untracked one. `[integrate] sidecars = "report"` in `graft.toml` keeps them
and lists them instead, for a project whose `foo.ext` and `foo.ext.thing`
are unrelated; the default is `"drop"`, because a stale sidecar is what a
landing leaves broken and listing it leaves the work to the person.

Rebase uses the same rule, taking the setting from the new base's
`graft.toml`. A rebase may also inherit a sidecar Root already had before
it (a deletion landed by something that did not know about sidecars); it
drops that one too, so a graft's view matches the target's intent rather
than the target's accident.

## Consequences

- A delete/modify no longer stops a landing, and it no longer needs the
  resolver hook. The `Merged` enum gained a variant, so every caller must
  say what it does with one; forecast treats it as a clean merge plus a
  note, rebase as a kept file, integrate as a kept file with an extra
  commit only if the change set needs one.
- A deletion still wins when the surviving side's copy is byte-identical
  to the base: a delete and re-add of the same text is invisible to a
  three-way merge, so nothing distinguishes it from a file nobody touched.
  The file can be restored from the landing commit's parent.
- Nothing detects a sidecar for a file edited in place, renamed, or
  deleted outside graft; a sidecar whose file was deleted by a hand-made
  git commit stays in Root until a graft deletes something beside it.
  `graft fsck` is the place to report those if it becomes a nuisance.
- A project whose `foo.ext` and `foo.ext.other` are independent files
  needs one line in `graft.toml` to keep them.
- Every other case merges byte for byte as before: the line merge,
  Mergiraf and the resolver are untouched.
