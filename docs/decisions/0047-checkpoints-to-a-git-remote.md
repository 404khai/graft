# 0047: Checkpoint live grafts to a git remote
Status: proposed

## Context

Andre (CAPY-1, field report 2026-12-15) ran four grafts in one Root on a
Mac. The machine went offline and every uncommitted change in those four
grafts became unreachable: the crew had to stop until it came back. Graft
today cannot move a live graft's state off the machine:

- `graft ring` (ADR 0013; on reflink grafts ADR 0038) names a checkpoint of
  one graft's delta inside one Root. A ring has no transport and never
  leaves `$GRAFT_HOME`.
- `graft materialize --branch --push` (ADRs 0020, 0042) exports a graft as
  *committed* git history: one commit, or one commit appending to a branch.
  It cannot express uncommitted changes, the op log or rings, and it lands
  in the user's branch namespace.
- `graft integrate` already copies objects between stores through
  `refs/graft/integrating/<id>` and a compare-and-swap branch move
  (ADR 0017). That mechanism works, but it is one-way into Root.
- `graft bud` copies a delta inside one Root. There is no bud across
  machines.
- A Root is identified by its canonical path plus its first commit
  (ADR 0002), so `roots/<root-id>/` — `graft.db`, `blobs/`, `layers/` —
  cannot simply be carried to another machine and used as is: the path,
  and often the ID, differ.

The gap is therefore state, not files. What has to survive is what makes a
graft *live*: its delta rows (`delta`: blob or `lower`, kind, target, mode,
mtime, opaque), its blobs in `blobs/`, its `op_log`, its `rings` and
`ring_delta`, its `claims`, its own git commits (the graft's `.git/objects`,
or Root's store for grafts registered as worktrees, ADR 0036), and, on
restore, a working local environment in place of the machine-local parts
(blueprint ports, databases and volumes; rendered env files; layers).

## Options considered

1. **Mirror the Root cache.** Push `roots/<root-id>/` to an object store
   (rsync, rclone, S3) and pull it into a fresh `$GRAFT_HOME`. Cheapest to
   build and captures everything verbatim. But the Root ID and every
   recorded path are machine-specific (ADR 0002); `layers/` dominates the
   size; blobs are shared across grafts, so a per-graft copy is coarse; and
   the remote needs credentials, a garbage-collection policy and a store
   abstraction that only Graft understands.
2. **Export and import one archive** (`graft checkpoint --to-file`,
   tar + zstd). Self-contained, works with no network and any transport,
   and is the fallback when a git host refuses large blobs. But every
   checkpoint re-uploads everything, with no dedup across grafts and no
   way to send only what the far side lacks; and it needs its own
   transport, authentication and store.
3. **Checkpoint refs on a git remote.** Write each checkpoint as a commit
   in Root's object store and push it under a namespaced ref of Root's
   existing remote. Git supplies transport, authentication, negotiation,
   dedup and hosting; the second checkpoint of a graft sends only new
   metadata and new blobs. Costs: the checkpoint format is ours to define,
   the remote is the repo (so the checkpoint is visible to whoever can
   read it), and hosts impose per-file and per-push limits.
4. **Push grafts as WIP branches.** `materialize --branch` with a generated
   message and `--push`, once per graft. Cheap to build now, but loses the
   uncommitted/committed distinction, the op log and rings; forces agents
   to commit half-finished work; and fills the branch namespace with
   checkpoints.
5. **Document the workaround.** Tell users to `materialize --branch --push`
   before closing the lid. Leaves the reported failure mode in place.

## Decision

Option 3. A **checkpoint** is the portable state of one live graft, stored
as a commit and reachable from a ref; **restore** turns it back into a live
graft. A checkpoint is not a ring (a rollback point inside a graft) and not
a materialize (committed history): it is the graft itself, including the
parts that have not been committed.

### `graft checkpoint <name>... [--label <l>] [-m <note>] [--json]`

For each graft, in this order, with no network:

1. Ask `graftd` to `sync` the graft (the same barrier `graft bud` and
   `graft ring` use), so pending writes are journaled and no `staged` row
   remains.
2. Read `delta`, `op_log`, `rings`, `ring_delta` and `claims` in one read
   transaction and record the last op's `seq`. The checkpoint is exactly
   the graft's state after that op, so replaying its op log still
   reproduces its delta (the Phase 6 invariant, ADR 0008).
3. Write one commit whose parent is the graft's base commit:

```
manifest.json      format version, graft name and id, backend, base
                   commit, the seq, the ring names, the Root's first
                   commit and origin URL (informational), the exclusions
                   that applied, and the graft's git refs
delta.json         one entry per delta row: path (base64, like the DB's
                   BLOB), kind, blob (blake3), lower, target, mode,
                   mtime, opaque
oplog.json         the op rows, sequence numbers included
rings/<label>.json each ring's delta entries
claims.json        the graft's claims, so Radar still sees intent
files/<aa>/<rest>  the contents of every referenced blob
git/pack           every commit reachable from the graft's HEAD and ring
                   refs that the base commit does not already have
```

4. Create `refs/graft/checkpoints/<graft>/<label>` at that commit, refusing
   a label that exists (the default is `ck-<seq>`; labels follow graft
   name rules). Nothing else in the graft or the Root changes.

The delta is one JSON file rather than a git tree of paths because a tree
cannot express what a delta entry means: a deletion, an `opaque` directory,
or a file whose contents come from the lower tree after a rename or a mode
change have no tree form, and `mtime` has none either. A tree would also
resend a directory's whole entry list whenever a path in it is added or
removed; that is small (a 1,000-entry directory costs about 2.9 KB
compressed with the new blobs, measured), but it is cost with no
counterpart in the JSON. Blob contents go into git with `hash-object -w`,
so identical content across grafts and checkpoints is stored once.

Reflink grafts have no op log and keep their rings as commits under
`refs/worktree/graft/rings/` (ADR 0038); their delta comes from the same
scratch-index walk a ring takes, so ignored files and layers are excluded
by construction. `oplog.json` is absent for them and their rings travel in
`git/pack`.

### `graft checkpoint push` and `graft restore`

`push` sends the local checkpoint refs to Root's remote with
compare-and-swap (`git push <remote> <sha>:<ref>`, no force without
`--force`). It reuses Root's remote and whatever authenticates it today —
an SSH key, a credential helper, `gh` — so there is no new service, secret
store or setup step. Checkpointing works offline and pushes later;
`graft checkpoint ls` marks checkpoints that have not been pushed.

`restore` is the inverse and always creates a **new** graft:

1. Fetch the checkpoint's objects (`git fetch <remote>
   refs/graft/checkpoints/<graft>/<label>`); refuse a base commit the local
   Root lacks, with the `git fetch` that would supply it.
2. Verify every blob's blake3 as it is written into `blobs/`; a mismatch is
   `Corrupt`, the same verdict `graft fsck` gives (ADR 0032).
3. Insert the delta, op log, rings and claims rows with the recorded
   sequence numbers, so the restored graft can take the next op, rewind to
   its rings, and keep the replay-equals-delta property.
4. Unpack `git/pack` into the new graft's `.git` and recreate its branches
   and ring refs: work the agent committed stays committed, work it did not
   stays uncommitted, exactly as on the source machine.
5. Provision the blueprint locally (a fresh port, database name and
   volumes), re-render the blueprint's env files from the local Root's
   templates and secrets, apply layers from the local cache, then mount.
   `--backend` picks the local backend, which may differ from the
   checkpoint's: a reflink graft on a Mac can come back as `nfs`.

```
$ graft checkpoint auth api --label before-flight
checkpointed 2 grafts (before-flight)
  auth  128 paths, 1.2 MiB  refs/graft/checkpoints/auth/before-flight
  api    41 paths, 88 KiB   refs/graft/checkpoints/api/before-flight
note: 2 paths left out as local-only (.env, .secrets); see [checkpoint] exclude in graft.toml
$ graft checkpoint push
pushed 2 checkpoints to origin (0.4 s)
$ graft restore auth@before-flight --as auth-on-laptop
restored auth as auth-on-laptop at ~/.local/share/graft/roots/<id>/mounts/auth-on-laptop
  backend reflink, base 4f2a1c9, 128 paths, rings: pre-refactor
note: 2 local-only paths were not restored (.env, .secrets); run setup to re-render them
```

### What a checkpoint carries, and what it leaves behind

| State | In a checkpoint | On restore |
| --- | --- | --- |
| File contents, modes, symlinks, mtime | yes, as blobs | written to the delta |
| Deletions and opaque directories | yes, as delta entries | written to the delta |
| Uncommitted vs committed | yes, op log and git pack | identical |
| Rings | yes | recreatable, `graft rewind` works |
| Claims | yes | Radar sees the restored graft |
| Op log and sequence numbers | yes (virtual), none (reflink) | replay property holds |
| Ignored files, build output, layers | no | rebuilt from the layer cache |
| Blueprint ports, databases, volumes | no | re-provisioned with new names |
| Rendered env files, secrets | no, by default | re-rendered from the local Root |
| The graft's index, `.git` config | no | rebuilt |

### Secrets

A checkpoint is data leaving the machine, so exclusion is a decision made
when it is written, not a flag on upload. Two sources of local-only paths:

- Every env file the graft's blueprint writes (`[[blueprint.*.env_files]]`,
  ADR 0015). For a virtual graft those files are in the delta and in
  `blobs/` today, which is why this cannot rely on `.gitignore`. The
  blueprint is parsed from the graft's own `graft.toml`, so no new table is
  needed; the resolved paths are recorded in the manifest so restore can
  say what is missing.
- `[checkpoint] exclude` globs in `graft.toml`, defaulting to `.env`,
  `.env.*`, `*.secrets`, `*.pem`, `*.key`, `*.p12`, `id_*` and `.netrc`.

A checkpoint that would include a matched path refuses and lists the paths,
unless `--include-secrets` is passed. Exclusions are reported on stdout at
checkpoint time and again on restore, so a restored graft never silently
lacks a file its owner expected.

There is no encryption in v1. A pushed checkpoint is plaintext in the
remote's object store: it inherits that repository's access control, and a
deleted checkpoint ref leaves its objects on the host until the host
collects them. `--include-secrets` therefore belongs with per-machine
media (an encrypted disk, a private repo), and the docs say so. Encrypted
checkpoints are possible later by encrypting blob contents before they are
written as git objects; that would also make the checkpoint opaque to the
host, at the cost of dedup across machines.

### Large files

Blobs are whole files (ADR 0008), so a checkpoint of an edited 1 GiB file
pushes 1 GiB for that version, and every checkpoint that changes it pushes
another. `[checkpoint] max_blob` (default 50 MiB per blob) warns when a
checkpoint crosses it, naming the paths and the host limits (GitHub rejects files over
100 MB and pushes over 2 GB). Chunk-level dedup, in the manner of casync,
is the lever for that, and it changes the blob format, so it is not in v1.
`--to-file` (option 2's archive, shipped in v1 as the no-network fallback)
carries large files without a host limit.

### Concurrency and conflicts on restore

- Checkpointing is read-only: it holds no graft lock, does not unmount and
  does not move `HEAD`, so an agent can keep working. The only barrier is
  `sync`, which journals writes that were already accepted.
- Two checkpoints of one graft are independent snapshots. Labels are
  refused when they exist, so a push is compare-and-swap and two machines
  cannot silently overwrite each other's checkpoint.
- Restore never overwrites: it refuses a name that is taken by a graft that
  is not pruned, and `--as` takes another. There is no cross-machine lock;
  the same checkpoint restored on two machines yields two live grafts that
  diverge from that point, and reconciling them is `graft integrate`'s job
  once work is committed, or a `bud` from a checkpoint later. A checkpoint
  is a copy, not a sync, and the docs say so in those words.
- Restore does not rebase: the graft keeps its recorded base, and sees
  Root's newer head the usual way, with `graft rebase` (ADR 0017).
- Restoring a graft whose base commit is missing locally is refused rather
  than approximated, because `lower` entries and the git pack both need the
  exact base tree.

### Cost

- Checkpoint: one `sync`, one read transaction, one hash pass over the
  graft's changed bytes, and one commit. `O(changed paths + changed bytes)`;
  nothing scales with the repo.
- Push: metadata `O(delta)` plus only the blobs the remote lacks. Measured
  on a 1,000-file fixture: 129 changed small files are a 2.8 KB pack (git
  delta-compresses the blobs; unchanged directory trees are not resent),
  and adding three files to that directory is a 2.9 KB pack including the
  resent tree. A later checkpoint sends the new metadata in full, since it
  is one file per table, plus content the remote lacks.
- Restore: `O(changed paths)` rows, `O(changed bytes)` of writes for a
  reflink graft (none for a virtual one until read), plus one fetch that
  git makes incremental.
- Storage: one object per distinct blob content per remote, so four grafts
  with overlapping edits and several checkpoints each cost about as much as
  their union of changed files.

## v1

1. Checkpoint format v1 and `graft checkpoint <name>...` to local refs
   (no network), for virtual and reflink grafts.
2. `graft checkpoint ls [--remote]`, `graft checkpoint prune
   <graft>@<label>` and `graft restore <graft>@<label> [--as]
   [--backend]`; `graft ls` and `graft status` name a graft's newest
   checkpoint, when it was taken and how many paths have changed since, and
   `graft ls --json` carries them as a `checkpoint` object in the per-graft
   object it already extends (ADR 0045).
3. `graft checkpoint push` against Root's remote, and `--to-file` /
   `restore --from-file` for transfer with no network at all.
4. Exclusion: blueprint env files, `[checkpoint] exclude`,
   `[checkpoint] max_blob`, `--include-secrets`.
5. Tests: a round-trip property test per backend (checkpoint →
   restore → the same delta, the same replayed op log, the same rings and
   the same git log), secret exclusion and its refusal, an integrity
   failure on a corrupted blob, and an e2e test against a `file://` bare
   remote. `graft fsck` gains a check that every checkpoint commit's
   manifest agrees with the objects it references.

## Not in v1

Encryption; chunk-level dedup for large files; automatic checkpoints on a
timer or on `graft integrate`; merging a checkpoint into an existing live
graft (`--onto`); Radar and the scheduler across machines; MCP tools;
remote-side retention and garbage-collection policy.

## Consequences

- New vocabulary term: **Checkpoint** — the portable state of one live
  graft, as a commit and a ref; distinct from a Ring and from a
  Materialize. AGENTS.md §2 and `docs/architecture.md` gain the row when v1
  lands.
- `docs/on-disk-format.md` grows a format version for the checkpoint ref
  namespace, the checkpoint commit layout and `[checkpoint]` in
  `graft.toml`; no `graft.db` table changes are needed, since claims, op
  log, rings and delta already exist.
- `graft.toml` gains a `[checkpoint]` section parsed by `graft-blueprint`
  next to `[integrate]` and `[radar]`.
- Checkpoint refs are namespaced away from branches, so `git branch -a`,
  `graft integrate` and `graft prune`'s tree matching never see them; only
  hosts that refuse refs outside `refs/heads` (none known; GitHub and
  GitLab accept them) need the `refs/heads/graft-checkpoints/*` fallback,
  which the `push` error names if it is ever hit.
- The remote becomes part of the trust boundary for graft state: whoever
  can read the repository can read every checkpoint in it, including work
  that was never committed to a branch.
