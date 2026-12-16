# 0057: A branch materialize writes objects, not a checkout

Status: accepted

## Context

`graft materialize --branch` is the crash-safety primitive: before anything
risky, an agent runs it to put the graft's files on a branch in Root and push
them, so a prune cannot lose the work. It is cheap to run often only if it is
cheap in absolute terms.

It used to work the way a person would: check the base commit out into a
scratch directory under `$GRAFT_HOME`, write the graft's changed files over
it, `git add -A --force`, `git write-tree`, `git commit`, push the scratch's
`HEAD` into Root's git directory, push the branch to the remote, then delete
the scratch. Every step after the first is work git does not need:

- the base tree is already in Root's object store, so checking it out copies
  files no one reads;
- `git add -A` walks and stats every file in the tree to find the handful the
  graft changed, which the delta already lists;
- the self-push moves objects from the scratch into Root that the tree
  writer could have written there directly;
- deleting the scratch unlinks every file again.

Measured on a dedicated XFS volume with the 10 000-file tree fixture
(`bench/results/linux-x86_64-xfs-2026-12-16-materialize-before/`), one
`materialize --branch --push` took 2.3-2.7 s against 0.4-0.7 s for `git
worktree add` + `git add` + `git commit` + `git push`. Per phase, from
`GRAFT_LOG=graft::timing=debug`: `git add -A --force` 1.50 s, the scratch
checkout 0.38 s, deleting it 0.52 s, the self-push 0.25 s, `git write-tree`
0.13 s, the diff itself 0.06 s, the real push 0.08 s. About 97 % of the
command was overhead around a two-file change.

## Options considered

Measured on the same fixture, machine and volume, for the step that turns the
change into a tree (the checkout, the walk, the tree; everything after is a
commit and a push the alternatives share):

| option | tree step, tree-10k XFS | whole command | verdict |
| --- | ---: | ---: | --- |
| scratch checkout, `git add -A`, `git write-tree` | ≈2.0 s (0.38 + 1.50 + 0.13) | 2.46 s | replaced |
| scratch index: `git read-tree`, `git hash-object -w` per changed file, `git update-index --index-info`, `git write-tree` | 0.145 s | ≈0.6 s | rejected: an extra process per changed file to get git's filters, and a 10 000-entry index written on every call |
| gix tree editor: write only the changed blobs, rewrite only the trees on their paths | 0.003 s | 0.22 s | **chosen** |

The tree editor is what makes this O(changed paths × depth) instead of
O(files): `gix`'s `Tree::edit` loads and rewrites only the subtrees an edit
touches, and the base's unchanged trees are reused by id.

## Decision

`Repo::tree_with_edits` writes the graft's changes as a tree in Root:
regular files go through git's own clean filters (`text`, `eol`, `ident` and
external `filter` drivers) so the blob is byte-for-byte what `git add` would
store, symlinks are written as their target, and deletions remove their
entry. `graft materialize` then makes the commit with `git commit-tree`
(`prepared_message` reproduces `git commit --cleanup=whitespace --trailer`
with `git stripspace` and `git interpret-trailers`, and `commit.gpgsign` is
honoured), and points the branch at it with one compare-and-swap reference
update instead of a self-push.

The command keeps what it had: the same branch contents (untracked files
included, ignored files and layers excluded), the same message, trailers and
author, `--append`'s refusal to undo review edits, `--parent`, the "already
has these files" case, and a failed `--push` that still leaves the branch in
Root. What changes:

- A crash or an error before the reference update leaves loose objects git
  collects and *no* branch. The old path could leave a branch in Root
  pointing at a commit the remote never saw.
- Pushing into Root's git directory no longer runs the `update` and
  `post-receive` hooks in Root's git directory. Root's object store and refs
  are still the only things touched, and Root's working tree is untouched.
- Materializing a branch that Root has checked out is refused with a clear
  message rather than git's "refusing to update checked out branch".

## Consequences

`materialize --branch --push` against the same `git worktree` baseline, three
runs per cell, on a dedicated loop-mounted volume (`bench/results/`, medians;
this machine's load average was 1.2-2.7 throughout, so the spreads are wide):

| fixture | filesystem | before | after | `git worktree` add + commit + push |
| --- | --- | ---: | ---: | ---: |
| tree-10k | XFS | 2.72 s (2.34 s, 7 runs) | 0.37 s (0.27 s, 7 runs) | 0.44 s |
| tree-10k | ext4 | 1.86 s (1.67 s, 7 runs) | 0.25 s (0.19 s, 7 runs) | 0.54 s |
| small (Node, 1k) | XFS | 515 ms | 183 ms | 239 ms |
| small (Node, 1k) | ext4 | 446 ms | 116 ms | 164 ms |
| rust (250 files) | XFS | 251 ms | 163 ms | 152 ms |
| rust (250 files) | ext4 | 297 ms | 113 ms | 123 ms |

The loss it was measured against — 4.3× on a 10 000-file tree — is gone: the
command is 7-9× faster than it was and now ahead of the worktree baseline on
every fixture except the 250-file Rust one on XFS, where what is left is one
process's fixed cost against three git processes' (163 ms against 152 ms,
inside their spreads). The virtual (FUSE) backend lands the same tree just as
readily: 244 ms on tree-10k against the reflink backend's 193 ms
(`bench/results/linux-x86_64-xfs-2026-12-16-materialize-fuse/`).

What remains is inherent: the diff over the graft's working tree (gix status),
the blobs and trees for what the graft changed, one commit object, and the
push itself, which the worktree pays too. Everything the old path did beyond
that — a 10 000-file checkout, a full-tree `git add`, a self-push and deleting
the checkout — is gone.

`graft materialize --dir`, `graft import` and `prune`'s `saved_on` still make
a scratch checkout, because they need the files on disk or compare whole
trees; they are the next candidates for the same treatment.
