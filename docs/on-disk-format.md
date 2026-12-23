# On-disk format

**Format version: 26** (metadata schema v14)

This file describes everything Graft persists. Any change to a structure
below bumps the format version, adds a migration, and updates this file in
the same PR (AGENTS.md §5).

## `$GRAFT_HOME`

Resolved in this order:

1. `$GRAFT_HOME`, if set and non-empty. It must be an absolute path.
2. Linux and other Unix: `$XDG_DATA_HOME/graft` if `$XDG_DATA_HOME` is an
   absolute path, else `$HOME/.local/share/graft`.
3. macOS: `$HOME/Library/Application Support/graft` if that directory
   exists (the default before ADR 0037), else `$HOME/.graft`.

Graft creates directories under `$GRAFT_HOME` with mode `0700`. Resolving the
path never creates anything; only commands that write state do.

```
$GRAFT_HOME/
├── config.toml                 optional user config
├── telemetry/                  only after `graft telemetry on` (ADR 0034)
│   ├── consent                 present while opted in
│   ├── queue.jsonl             queued events, one JSON object per line
│   ├── sending.jsonl           a batch being uploaded
│   ├── last-sent               time of the last upload attempt
│   └── send.lock               held by the one sender
├── crashes/                    a text file per panic of graft or graftd,
│                               newest 20 kept (ADR 0030)
├── reports/                    mode 0700, `graft doctor --report` bundles,
│                               each mode 0600 (ADR 0030)
├── run/                        mode 0700, graftd's runtime files (ADR 0007)
│   ├── graftd.sock             JSON-RPC socket, mode 0600 (see `run/` below)
│   ├── graftd.lock             OS file lock held by the running graftd
│   ├── graftd.log              graftd's stderr when started by the CLI
│   └── graftd.log.1            the previous log, moved aside at 8 MiB when
│                               graftd starts (ADR 0031)
└── roots/
    └── <root-id>/              one directory per Root, mode 0700
        ├── graft.db            SQLite metadata (+ graft.db-wal, graft.db-shm)
        ├── blobs/              mode 0700, delta blobs (ADR 0008)
        │   ├── <aa>/<rest>     a blob, named by its blake3 hash, mode 0444
        │   └── tmp/            blobs being written; renamed into place
        ├── grafts/             per virtual graft, mode 0700
        │   └── <graft-id>/
        │       ├── work/<n>    staging files of files open for writing
        │       ├── git/        the graft's .git, created on first use
        │       └── dotgit          (v18) instead of git/, for a graft
        │                           registered as a git worktree
        ├── integrate/          mode 0700, Integrate's checkouts (ADR 0017)
        │   └── landing-bay/    (v22) the landing bay: the one checkout
        │                       landings merge into, reset between them and
        │                       kept at the target's head (ADR 0063); its
        │                       .git/GRAFT_BAY holds the commit it is at
        │                       and `clean`, `leftover` or `dirty`
        │                       (ADR 0071)
        │                       Other entries are scratch checkouts of one
        │                       request (`graft materialize`'s export, or a
        │                       bay being replaced), removed when done
        ├── integrate.lock      OS file lock held while the queue is worked
        ├── copy-fallback       (v19) the reason `graft new` last warned
        ├── written-by          (v23) the graft that last opened this Root
                                about copying instead of reflinking; it
                                warns again only for another reason
                                (`fs.copy_warning`)
        ├── trash.lock          OS file lock held while retired working
        │                       trees are deleted (v14, ADR 0028)
        ├── radar/              mode 0700, Radar's scratch checkouts (ADR 0016);
        │                       each is removed when its check ends
        ├── tmp/                mode 0700, created by `graft run` (ADR 0014)
        │   ├── <graft-id>/     a graft's private TMPDIR, mode 0700;
        │   │                   removed when the graft is pruned
        │   └── scratch-<pid>-<nanos>/  (v20) the home, TMPDIR and XDG
        │                       directories of one gate, resolver or Radar
        │                       check, mode 0700, removed when it ends
        │                       (ADR 0053)
        ├── logs/               mode 0700, created by the first layer build
        │   └── layer-<layer-key>.log  mode 0600, output of the build that
        │                       made the layer; removed with the layer by
        │                       `graft gc`, and never kept for a failed build
        ├── layers/             mode 0700, the layer cache (ADR 0004)
        │   ├── <layer-key>/    a complete layer (directory tree)
        │   ├── <layer-key>.lock  OS file lock held by builders and gc
        │   └── .tmp-<layer-key>/ a layer being installed
        └── mounts/             mode 0700
            ├── <name>/         a reflink graft's working tree, or a FUSE
            │                   graft's mount point (see "Grafts" below)
            ├── .tmp-<graft-id>/  a graft being built; renamed to <name>/
            └── .trash-<graft-id>/ a pruned reflink graft's working tree,
                                being deleted in the background (v14)
```

Entries in `roots/` whose name is not a valid Root ID, or that contain no
`graft.db`, are ignored.

`graft forget` removes one `<root-id>/` directory entirely — its database,
blobs, layers and mounts — and nothing outside it: the repository it was
registered from keeps every file, and so do its `refs/graft/*` pins
(ADR 0074). It refuses while the Root holds a graft that is not pruned.

## Format history

| Version | Change | Migration |
| --- | --- | --- |
| 1 | `$GRAFT_HOME` layout, IDs, `graft.db` schema v1 | — |
| 2 | Adds `mounts/`, graft repositories and `refs/graft/<graft-id>` pins in Root | None: additive; v1 never created these |
| 3 | Adds `layers/` and schema v2 (`layers`, `layer_refs`, `trusted_commands`) | Schema v1 → v2 runs automatically on open; tables only added |
| 4 | Adds `run/` (graftd) and schema v3 (`grafts.backend`) | Schema v2 → v3 runs automatically on open; existing grafts become `reflink` |
| 5 | Adds `blobs/`, `grafts/` and schema v4 (`delta`, `staged`, `op_log.mode/mtime/target`) | Schema v3 → v4 runs automatically on open; tables and nullable columns only added |
| 6 | Schema v5: `grafts.backend` accepts `nfs`; the socket moves to `/tmp/graft-<uid>/` when `run/graftd.sock` would be too long | Schema v4 → v5 rebuilds `grafts` (foreign keys off, checked before commit); every row and child row is kept |
| 7 | Schema v6: Bud and Ring (`grafts.budded_from`, `op_log.to_seq` and the `rewind` op, tables `rings` and `ring_delta`; ADR 0013) | Schema v5 → v6 runs automatically on open; tables and nullable columns only added |
| 8 | Adds `tmp/<graft-id>/`, the private temp dir of `graft run` (ADR 0014); `trusted_commands` also holds approved `[sandbox] write` paths | None: additive; created on first `graft run`, removed by prune |
| 9 | Schema v7: Blueprints (`grafts.blueprint`, table `graft_resources`; ADR 0015) | Schema v6 → v7 runs automatically on open; a table and a nullable column only added |
| 10 | Adds `radar/` (scratch checkouts of Radar's behaviour checks) and schema v8 (`radar_checks`; ADR 0016) | Schema v7 → v8 runs automatically on open; a table only added |
| 11 | Adds `integrate/` (scratch checkouts), `integrate.lock`, schema v9 (`integrations`) and transient `refs/graft/integrating/<graft-id>` refs in Root (ADR 0017) | Schema v8 → v9 runs automatically on open; a table only added |
| 12 | Schema v10: `claims` and `admissions` (ADR 0018) | Schema v9 → v10 runs automatically on open; tables only added |
| 13 | Adds `logs/layer-<layer-key>.log` (layer build output); an `integrate/` scratch checkout may outlive one request within a queue run (ADR 0021) | None: additive; layers built before v13 simply have no log, and Graft never reads the logs |
| 14 | Adds `mounts/.trash-<graft-id>/` (a pruned reflink graft's tree awaiting background deletion) and `trash.lock` (ADR 0028) | None: additive; v13 never created them, and older binaries never list `mounts/`, so they leave them in place |
| 15 | Adds `crashes/<binary>-<ms>-<pid>.txt` (panic details) and `reports/report-<ms>.json` (diagnostics bundles; ADR 0030) | None: additive; Graft only reads them back to build a new report, and either directory may be deleted at any time |
| 16 | Adds `run/graftd.log.1` (ADR 0031) | None: additive; never read by Graft except into a report |
| 17 | Adds `telemetry/` (ADR 0034) | None: additive; created only on opt-in, deleted on opt-out |
| 18 | Adds `git.worktrees` to `config.toml`; grafts created with it on are git worktrees of Root: a registration in Root's `.git/worktrees/graft-<name>/`, a `refs/heads/graft-live/<name>/live` branch, `extensions.worktreeConfig` in Root's config, and `grafts/<graft-id>/dotgit` for virtual grafts (ADR 0036) | None: additive and opt-in; a graft's layout is read from disk, so grafts from earlier formats keep their private repositories |
| 19 | Adds `fs.copy_warning` to `config.toml` and `copy-fallback` (UTF-8 text, the copy reason last warned about) to each Root's directory (ADR 0044) | None: additive; a Root without the file warns once more, and older binaries ignore it |
| 20 | Adds `tmp/scratch-<pid>-<nanos>/`, the writable home of one gate, resolver, Radar, layer build or blueprint setup run (ADR 0053, ADR 0055) | None: additive and transient; one left by a killed process is small and never read back |
| 21 | Schema v11: `grafts.workdir`, the directory an adopted graft lives in (ADR 0051); a graft with no `workdir` keeps its working tree under `mounts/` | Schema v10 → v11 runs automatically on open; one nullable column added |
| 22 | `integrate/landing-bay/` and its `GRAFT_BAY` state file: the checkout landings reuse instead of making one per request (ADR 0063); landings no longer create `refs/graft/integrating/<graft-id>` in Root | None: additive and transient; an older binary sees an extra directory under `integrate/` and ignores it, and a bay it finds is reset by the newer one |
| 23 | Schema v12: `grafts.base_ref`, the ref a graft was based on, and `new.from` in `config.toml` (ADR 0073) | Schema v11 → v12 runs automatically on open; one nullable column added, so grafts from earlier formats simply have no recorded ref |
| 24 | Adds `written-by` (UTF-8 text, the graft version that last opened the Root) to each Root's directory (ADR 0079) | None: additive; a Root without the file shows "no writing graft recorded" until the next command opens it, and older binaries ignore it |
| 25 | Schema v13: ref grafts — `grafts.kind` (`graft` or `ref`), the revision it serves in `grafts.ref`, and the working-tree directories it overlays read-only in `grafts.overlays` (ADR 0081) | Schema v12 → v13 runs automatically on open; every existing graft becomes `kind = 'graft'`, and the two nullable columns are added |
| 26 | Schema v14: `claims.scope` (`file` or `prefix`), so a claim on a directory covers every file under it, including files created later (ADR 0090) | Schema v13 → v14 runs automatically on open; every existing claim becomes `file`, which is what it already meant |

## `config.toml`

TOML. Optional; a missing file means defaults. Unknown keys are an error.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `log.filter` | string | `"warn"` | `tracing` filter directive. `$GRAFT_LOG` overrides it. |
| `fs.backend` | string | `"reflink"` | Backend for new grafts: `reflink`, `fuse` (Linux) or `nfs` (macOS). `$GRAFT_FS` and `graft new --backend` override it. |
| `fs.copy_warning` | string | `"once"` | (v19) When `graft new` warns that it copied files instead of reflinking them: `once` per Root and reason (recorded in `copy-fallback`), `always`, or `never`. The counts line on stdout and `graft doctor` report copies either way (ADR 0044). |
| `git.worktrees` | bool | `false` | (v18) Register grafts created from now on as git worktrees of Root, so `git worktree list`, editors and git clients list them (ADR 0036). Existing grafts keep their layout. |
| `new.from` | string | none | (v23) The ref `graft new` bases a graft on when it is given no `--from`: `origin/main`, a branch, a tag or a commit. Without it a graft starts from Root's HEAD, and `graft new` warns when that is not the default branch (ADR 0073). |

## Identifiers

All IDs are stored and printed as lowercase hex. Parsers reject uppercase
and any other length.

| Type | Bytes | Text | How it is made |
| --- | --- | --- | --- |
| `RootId` | 16 | 32 hex chars | Derived; see below |
| `GraftId` | 16 | 32 hex chars | 16 random bytes from the OS (`getrandom`) |
| `BlobHash` | 32 | 64 hex chars | `blake3` of the blob contents |
| `CommitId` | 20 or 32 | 40 or 64 hex chars | git object ID (SHA-1 or SHA-256) |

### Root ID derivation

```
root_id = blake3::derive_key("graft root-id v1",
                             canonical_path_bytes || 0x00 || first_commit_hex)[0..16]
```

- `canonical_path_bytes`: the canonicalised path of the working tree's top
  level, as raw OS bytes (non-UTF-8 paths are used as-is).
- `first_commit_hex`: the commit reached by following first parents from
  HEAD until a commit has none (in a shallow clone, the shallow boundary).

The Root ID is computed once, at `graft init`. Afterwards a repository's
Root is found by path, not by recomputing the ID; see
[ADR 0002](decisions/0002-root-identity-and-lookup.md).

### Graft names

1 to 40 characters of `[a-z0-9-]`, starting with a letter or digit and not
ending with a hyphen. Unique among a Root's grafts that are not pruned.

## Timestamps

`INTEGER` milliseconds since the Unix epoch, UTC. Printed as RFC 3339
(`2026-10-31T10:32:58.123Z`).

## Paths

Paths are stored as `BLOB`s of raw OS bytes, never as text, so every path
round-trips exactly.

## `graft.db`

SQLite 3, one database per Root.

- Journal mode `WAL`; `synchronous = NORMAL` (a crash can lose the most
  recent commits but never corrupts the database); `foreign_keys = ON`.
- Writers wait up to 30 s for a lock (`busy_timeout`).
- All tables are `STRICT`.
- The schema version is `PRAGMA user_version`.

### Schema versions and migrations

Migration `n` takes the schema from version `n - 1` to `n`. Migrations are
SQL files in `crates/graft-store/src/schema/`, applied in order inside one
`BEGIN IMMEDIATE` transaction when a database is opened, so concurrent
openers serialise and a failed migration leaves the database untouched. A
database with a version newer than the running Graft supports is refused,
never downgraded. Released migration files are hash-pinned by a test and
must never be edited.

| Version | Migration | Changes |
| --- | --- | --- |
| 1 | `v1.sql` | `roots`, `grafts`, `op_log` |
| 2 | `v2.sql` | `layers`, `layer_refs`, `trusted_commands` |

A database with a newer version than the running Graft is refused with the
version it found, the graft recorded as having written it (see below), and
the instruction to upgrade; it is never downgraded or edited.

### `written-by`

`$GRAFT_HOME/roots/<root-id>/written-by`, next to `graft.db`. UTF-8 text,
mode 0600, one `key=value` per line:

```text
version=0.3.0
schema=11
opened=2026-12-16T10:30:00.000Z
```

The graft that last opened the Root writes it, and rewrites it only when the
version or the schema changed. It is a sidecar rather than a column so that
recording it can never make a Root unreadable to an older graft, and it is
never load-bearing: a missing or malformed file only means `graft doctor`
says "no writing graft recorded".

`schema` is the schema version that graft left behind, so the pair answers
both questions at once: which graft wrote this Root, and can this binary
open it. `graft doctor` compares every Root's schema with its own and says
what that means — current, older (the next command that opens it migrates
it, and migrations are one-way) or newer (this binary cannot open it);
`graft doctor --json` carries the same facts as `roots[].standing` and
`roots[].written_by`. The command that migrates a Root says so on stderr.

### `roots`

The Root this database belongs to. Exactly one row.

| Column | Type | Notes |
| --- | --- | --- |
| `singleton` | INTEGER PK | Always `1` (`CHECK`) |
| `root_id` | TEXT | `RootId`; equals the directory name |
| `path` | BLOB | Canonical working-tree path at registration |
| `first_commit` | TEXT | `CommitId` used to derive `root_id` |
| `registered_at` | INTEGER | Timestamp |

### `grafts`

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT PK | `GraftId` |
| `name` | TEXT | Graft name |
| `base_commit` | TEXT | `CommitId` the graft was created from |
| `state` | TEXT | `created`, `live`, `integrated` or `pruned` |
| `created_at` | INTEGER | Timestamp |
| `updated_at` | INTEGER | Timestamp of the last change to the row |
| `backend` | TEXT | (v3) `reflink` or `fuse`, (v5) or `nfs`; default `reflink` (ADRs 0006, 0009) |
| `budded_from` | TEXT | (v6) `GraftId` of the graft this one was budded from, or `NULL`. Not a foreign key: the source may be pruned first |
| `blueprint` | TEXT | (v7) Blueprint the graft was created with, or `NULL` (ADR 0015) |
| `workdir` | BLOB | (v11) Absolute path of an adopted graft's working tree, outside `$GRAFT_HOME`; `NULL` for a graft whose working tree graft created (ADR 0051) |
| `base_ref` | TEXT | (v12) The ref the graft was based on, as `graft new` was told to read it: the branch Root's HEAD was on, `--from`'s value, or `new.from`. `NULL` for grafts recorded before v12 and for a graft whose base a rebase or reopen moved (ADR 0073) |
| `kind` | TEXT | (v13) `graft` for a workspace, `ref` for a read-only view of one revision (ADR 0081) |
| `ref` | TEXT | (v13) The revision a ref graft serves as it was typed (`origin/main`); `NULL` for a graft. Informative only: a ref graft's identity is its `base_commit` |
| `overlays` | BLOB | (v13) Repository-relative paths of Root's working-tree directories a ref graft serves read-only, NUL-separated; `NULL` when there are none |

Index `grafts_name_unique`: unique `name` where `state <> 'pruned'`.

State changes: any state may move to any other state except itself, and
`pruned` is terminal.

A ref graft (ADR 0081) is `live` from the moment it is recorded, because a
read-only view has no lifecycle beyond existing. It holds no delta, claims
nothing and is not a live *workspace*: Radar, `graft ls`'s graft table and
the commands that change a graft skip `kind = 'ref'`. Its layers are the
same `layer_refs` rows a workspace uses, so a layer is shared rather than
built per ref.

### `op_log`

Created in v1 and written from the delta store phase on. `WITHOUT ROWID`.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `seq` | INTEGER | Per-graft sequence number, from 1 |
| `at` | INTEGER | Timestamp |
| `kind` | TEXT | `create`, `write`, `truncate`, `mkdir`, `symlink`, `unlink`, `rmdir`, `rename`, `chmod`, `touch`, (v6) `rewind` or (format 11) `rebase` |
| `path` | BLOB | Repo-relative path |
| `path_to` | BLOB | Destination for renames, else `NULL` |
| `blob` | TEXT | Resulting `BlobHash`, if any |
| `actor` | TEXT | Optional caller-supplied actor or tool-call ID |
| `mode` | INTEGER | (v4) Permission bits, for `create`/`write`/`truncate`/`mkdir`/`chmod` |
| `mtime` | INTEGER | (v4) Explicit modification time in ms, for `touch` |
| `target` | BLOB | (v4) Symlink target, for `symlink` |
| `to_seq` | INTEGER | (v6) For `rewind`: the sequence number whose state the graft returned to (0: the empty delta). `path` is empty |

`path` is the source of a `rename` and `path_to` its destination; `blob`
is the file's new contents for `create`, `write` and `truncate`. A
graft's op log replayed from empty through `Delta::replay` reproduces its
`delta` rows exactly (ADR 0008); a `rewind` restores the state replay had
right after op `to_seq` (ADR 0013); a `rebase` (its new base commit, as
hex, in `target`; `path` empty) starts again from empty over the new
base's tree (ADR 0017). A bud starts with a copy of its
source's op log, sequence numbers included.

### `delta` (v4)

`WITHOUT ROWID`. One row per path that the graft overrides; paths are
graft-relative bytes, `/`-separated.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `path` | BLOB | Graft-relative path |
| `kind` | TEXT | `file`, `symlink`, `dir` or `tombstone` |
| `blob` | TEXT | A file's contents as a `BlobHash`, or `NULL` |
| `lower` | BLOB | A file whose contents are the lower tree's at this path (after a rename or mode change), or `NULL`. A file has exactly one of `blob` and `lower` |
| `target` | BLOB | A symlink's target |
| `mode` | INTEGER | Permission bits of a file or directory |
| `mtime` | INTEGER | Modification time in ms, or `NULL` for the base commit's time |
| `opaque` | INTEGER | 1 if a directory hides everything the lower tree has below it |

Primary key `(graft_id, path)`. Index `delta_by_blob` on `blob`. A
`tombstone` hides the path and everything the lower tree has below it. The
lower tree is the base commit's tree with the graft's layers overlaid.

### `staged` (v4)

`WITHOUT ROWID`. Files open for writing whose contents are in
`grafts/<graft-id>/work/<id>` and not yet journaled. graftd journals them
on the next mount after a crash.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `id` | INTEGER | Staging file number |
| `path` | BLOB | The file's current path in the graft |
| `mode` | INTEGER | Its permission bits |

Primary key: `(graft_id, seq)`.

### `claims` (v10)

`WITHOUT ROWID`. A graft's soft claim on a file, one symbol in it, or every
file under a directory (ADR 0018, ADR 0090). Only claims of `live` grafts
count.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `path` | TEXT | Graft-relative path: the file, or the directory of a `prefix` claim |
| `symbol` | TEXT | Qualified symbol as Radar names it, or `''` for the whole file |
| `scope` | TEXT | `file` (the path itself, or one symbol in it) or `prefix` (every path at or under it, created later included); v14 |
| `plan` | TEXT | The plan that created it (16 hex digits of blake3 over Root's HEAD and the task), or `NULL` |
| `plan_order` | INTEGER | The node's position in that plan, or `NULL` |

Primary key `(graft_id, path, symbol)`; index `claims_by_path`. A `prefix`
claim has no symbol, and covers files it does not name.

### `admissions` (v10)

Refused writes: `id` (INTEGER PK, `AUTOINCREMENT`), `graft_name`, `path`,
`verdict` (naming the holder), `at`.

### `integrations` (v9)

The Integrate queue (ADR 0017), one row per `graft integrate` request.
Rows have no foreign key, so the history outlives its grafts.

| Column | Type | Notes |
| --- | --- | --- |
| `id` | INTEGER PK | Queue order (`AUTOINCREMENT`) |
| `graft_id`, `graft_name` | TEXT | The graft, and its name when queued |
| `target` | TEXT | The branch it lands on |
| `message` | TEXT | The commit message given with `-m`, or `NULL` |
| `dry_run` | INTEGER | 1 for `--dry-run` |
| `state` | TEXT | `queued`, `running`, `conflict`, `failed`, `landed` or `checked` (a dry run that passed) |
| `commit_id` | TEXT | The commit it created, once landed |
| `output` | TEXT | What the steps reported: structural merges, resolver and gate output, conflicts |
| `enqueued_at`, `updated_at` | INTEGER | Timestamps |

Index `integrations_by_state` on `(state, id)`. A row left `running` by an
interrupted `graft integrate` is queued again by the next one.

### `radar_checks` (v8)

Results of Radar's speculative test runs (ADR 0016).

| Column | Type | Notes |
| --- | --- | --- |
| `fingerprint` | TEXT PK | blake3 (derive key `graft radar check v1`) of the test command, the base commit, and each graft's name and changed files (path and new contents) |
| `outcome` | TEXT | `pass`, `fail`, `conflict`, `timeout` or `error` |
| `output` | TEXT | The last 4,000 bytes of the command's output; for `conflict`, the conflicting paths |
| `checked_at` | INTEGER | Timestamp; rows older than a week are deleted when a check is recorded |

### `graft_resources` (v7)

`WITHOUT ROWID`. What a graft's blueprint provisioned, so prune can
release it (ADR 0015). A row is written before its resource is created.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `kind` | TEXT | `port`, `postgres-database`, `docker-volume` or `docker-network` |
| `name` | TEXT | The blueprint's port or service name |
| `value` | TEXT | Port number, database name, or Docker volume/network name |

Primary key `(graft_id, kind, name)`. Unique index
`graft_resources_value_unique` on `(kind, value)`: a port or name belongs
to one graft of the Root. `grafts.blueprint` (v7, TEXT or `NULL`) names the
blueprint a graft was created with.

Docker resources are named `graft-<first 8 hex of root-id>-<graft>-<service>`
and labelled `dev.graft.id=<graft-id>`; prune removes only resources that
carry that label. Postgres databases are named `<template>_<graft>` with
hyphens as underscores, at most 63 bytes.

### `rings` (v6)

`WITHOUT ROWID`. Named checkpoints of a graft's delta (ADR 0013).

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` |
| `label` | TEXT | `RingLabel` (graft name rules); `undo-<seq>` is taken by `graft rewind` |
| `seq` | INTEGER | Sequence number of the graft's last op when the ring was taken, 0 if none |
| `created_at` | INTEGER | Timestamp |

Primary key `(graft_id, label)`.

### `ring_delta` (v6)

`WITHOUT ROWID`. Each ring's copy of the graft's `delta` rows, with the
same columns as `delta` plus `label`. References `rings (graft_id, label)`,
`ON DELETE CASCADE`. Primary key `(graft_id, label, path)`; index
`ring_delta_by_blob` on `blob`.

### Blob references

A blob in `blobs/` is kept while any `delta` or `ring_delta` row names it
(mark and sweep, no counters). Bud and ring add rows, so they add
references; rewind and prune remove rows. The sweep runs on prune and
`graft gc`, under graftd's write locks or `graftd.lock`.

### `layers` (v2)

| Column | Type | Notes |
| --- | --- | --- |
| `layer_key` | TEXT PK | `LayerKey`; equals the directory name in `layers/` |
| `path` | BLOB | The layer's path in a graft |
| `build` | TEXT | The command that built it |
| `built_at` | INTEGER | Timestamp |

### `layer_refs` (v2)

`WITHOUT ROWID`. Primary key `(graft_id, layer_key)`; index on `layer_key`.

| Column | Type | Notes |
| --- | --- | --- |
| `graft_id` | TEXT | References `grafts`, `ON DELETE CASCADE` (pruning releases) |
| `layer_key` | TEXT | References `layers`, no cascade (a referenced layer cannot be deleted) |

### `trusted_commands` (v2)

| Column | Type | Notes |
| --- | --- | --- |
| `command_hash` | TEXT PK | `CommandHash` of an approved layer's commands |
| `description` | TEXT | What was approved, e.g. ``node_modules: build `npm ci` `` |
| `trusted_at` | INTEGER | Timestamp |

## Layer keys and command hashes

Both are 32-byte `blake3::derive_key` outputs, printed as 64 hex characters.
Every field is prefixed with its length as a little-endian `u64`.

```
layer_key    = derive_key("graft layer v1",
                 path, build, toolchain-or-"", toolchain-output,
                 OS, ARCH, count, (input-path, input-contents)*)
command_hash = derive_key("graft trust v1", path, build, toolchain-or-"")
```

Inputs are read from the graft's base commit, not from any working tree.



Each graft is a standalone git repository at `mounts/<name>/`
([ADR 0003](decisions/0003-reflink-graft-layout.md)):

| Path | Contents |
| --- | --- |
| `.git/HEAD` | `ref: refs/heads/graft/<name>` |
| `.git/refs/heads/graft/<name>` | The base commit, until the graft commits |
| `.git/objects/info/alternates` | Canonical path of Root's `objects/` directory |
| `.git/config` | `[include] path = <Root's .git/config>`, then `core.bare = false`, `core.logallrefupdates = true`, and a `root` remote whose URL is Root's working tree |
| `.git/shallow` | Copy of Root's, if Root is shallow |
| `.git/info/exclude` | Copy of Root's, if present, followed by an anchored, escaped line per layer path (`/node_modules/`) |
| `.git/index` | Index of the base tree, with real stat data |

Objects the graft creates (its own commits) live in the graft's own
`.git/objects/`. Roots that set `core.worktree` are refused.

### Grafts registered as git worktrees (v18)

With `git.worktrees = true`, a new graft is also a linked worktree of
Root ([ADR 0036](decisions/0036-grafts-as-git-worktrees.md)). Its git
state lives in Root's git directory, in git's own worktree layout:

| Path (in Root's common git dir) | Contents |
| --- | --- |
| `worktrees/graft-<name>/HEAD` | `ref: refs/heads/graft-live/<name>/live` |
| `worktrees/graft-<name>/commondir` | `../..` |
| `worktrees/graft-<name>/gitdir` | Absolute path of the graft's `.git` file (`mounts/<name>/.git`) |
| `worktrees/graft-<name>/index` | Index of the base tree; for a virtual graft, built on first use of `.git` |
| `worktrees/graft-<name>/config.worktree` | `core.checkStat = minimal` and `core.trustctime = false` for virtual grafts; `core.excludesFile` for grafts with layers |
| `worktrees/graft-<name>/graft-exclude` | The user's global excludes file, followed by an anchored line per layer path; only for grafts with layers |
| `worktrees/graft-<name>/locked` | Virtual grafts only: a reason naming `graft prune <name>`, so `git worktree remove` and `git worktree prune` leave them alone |
| `refs/heads/graft-live/<name>/live` | The graft's branch, created at the base commit |
| `config` | `[extensions] worktreeConfig = true`, added once, under git's `config.lock` protocol |

The graft's `.git` is a file, `gitdir: <worktrees/graft-<name>>`. A
reflink graft is first built as above in `mounts/.tmp-<graft-id>/`; once
renamed into place, its index moves into the registration and `.git`
becomes that file. A virtual graft serves `.git` read-only from
`grafts/<graft-id>/dotgit`. Commits made in a registered graft are in
Root's object store. Scratch checkouts (Integrate, Radar, layer builds,
materialize) are never registered.

Graft never overwrites a registration whose `gitdir` names another path,
or a `graft-live/<name>/live` branch with commits on no other ref. Prune
removes the registration only if its `gitdir` names this graft, and the
branch unless another worktree has it checked out or (without `--force`)
it holds commits on no other ref.

A graft is built in `mounts/.tmp-<graft-id>/` and renamed into place when
complete, so `mounts/<name>/` is never half-built. A leftover `.tmp-*`
directory is a failed or interrupted `graft new`, and prune removes it.

### Virtual grafts: FUSE (v4, writable from v5) and NFS (v6)

A graft with `backend = 'fuse'` (Linux) or `'nfs'` (macOS, served over
NFSv3 loopback, ADR 0009) stores no working tree. `mounts/<name>/`
is an empty directory (mode `0700`) used as the mount point; `graftd`
mounts the graft's delta over its lower tree there (ADRs 0006 and 0008).
Changed file contents are blobs in `blobs/`; `.git` inside the mount is
served from `grafts/<graft-id>/git/`, which has the same layout as a
reflink graft's `.git` plus `core.checkStat = minimal` and
`core.trustctime = false`, and is created on first use. A graft that
should be mounted is one with a virtual backend in state `live`; `graftd`
remounts every such graft of its platform's kind when it starts.

Blobs are shared by content across a Root's grafts. A blob no `delta` row
references is deleted by `graft gc` or `graft prune`, under graftd's write
locks (or holding `run/graftd.lock` when no daemon runs).

## `run/` (v4)

Created by `graftd` with mode `0700`; the daemon refuses to start if it is
owned by another user or accessible by group or others. `graftd.sock` is
created with mode `0600`. `graftd.lock` is held with an exclusive OS file
lock for the daemon's lifetime; a socket whose lock is free is stale and is
replaced. The protocol is in ADR 0007.

Unix socket paths are limited to about 100 bytes. When
`run/graftd.sock` would be longer (a deep `$GRAFT_HOME`), the socket is
`/tmp/graft-<uid>/<first 16 hex chars of blake3($GRAFT_HOME)>.sock`
instead (format v6). `graftd` creates `/tmp/graft-<uid>` with mode `0700`
and refuses it if it is a symlink, is owned by anyone other than
`$GRAFT_HOME`'s owner, or is accessible by group or others.

## Refs in Root

| Ref | Points at | Lifetime |
| --- | --- | --- |
| `refs/graft/<graft-id>` | The graft's base commit | `graft new` to `graft prune`; keeps the base reachable so `git gc` cannot prune it |
| `refs/heads/graft-live/<name>/live` | (v18) A registered graft's checked-out branch | `graft new` to `graft prune`; kept by prune when it holds commits on no other ref |

`graft integrate` copies a landing's new objects (the commit, the trees on
changed paths, the blobs) into Root's object store directly, since the
checkout it built them in shares Root's objects through an alternate
(ADR 0063; before v22 this was a push to
`refs/graft/integrating/<graft-id>`), then moves the target branch with
compare-and-swap (`git update-ref <ref> <new> <old>`). In `branch` mode it
creates or moves `refs/heads/graft/<name>` instead.


## Graft lifecycle on disk

`graft new` writes in this order, undoing completed steps on failure:

1. `grafts` row in state `created` (reserves the name)
2. `mounts/.tmp-<id>/`, renamed to `mounts/<name>/`
3. `refs/graft/<id>` in Root
4. for each layer, holding `layers/<key>.lock`: build it into the cache if
   missing, insert `layers` and `layer_refs` rows, reflink it into the graft
5. state `live`

For a FUSE graft, step 2 creates the empty `mounts/<name>/`; step 4 builds
missing layers in a temporary reflink graft `mounts/.tmp-<id>/` that is
removed afterwards, and records the references without copying anything;
then `graftd` mounts the graft before step 5. Prune refuses if the delta has
changes against the base or `.git` has commits Root lacks, unless
`--force`. It asks `graftd` to unmount the graft (lazily if busy), which
then removes the empty mount point with `rmdir` (never recursively),
`grafts/<graft-id>/`, the graft's `delta` and `staged` rows, and
unreferenced blobs; the CLI then deletes the pin ref and the record.

`graft prune` marks the row `pruned`, renames `mounts/<name>/` to
`mounts/.trash-<id>/` and starts a detached `graft __empty-trash`, which
deletes every `.trash-*` under `trash.lock` (`--wait` deletes before
returning; `graft gc` finishes a delete that was interrupted). It removes
any `mounts/.tmp-<id>/`, deletes `refs/graft/<id>`, and finally deletes the row
(which deletes its `layer_refs`). Layers stay in the cache until `graft gc`,
which, holding each layer's lock, removes layers with no references and
leftover `.tmp-*` installs. Lock files are left in place.
A prune interrupted part-way is resumed by running `graft prune <name>`
again.

`graft adopt <path>` (ADR 0051) writes in this order: for a directory with
no repository of its own, a `.git` directory there (base commit, Root's
objects through `objects/info/alternates`, an index built from the base
tree); the `grafts` row in state `live` with `workdir` set; and
`refs/graft/<id>` in Root. It creates nothing under `mounts/`. A failure
removes the `.git` it wrote and the pin. `graft prune` of an adopted graft
deletes the pin, any staging and the row, and leaves the directory — and
the `.git` adopt wrote — in place.

`graft reopen <name>` (ADR 0052) moves an `integrated` graft's
`base_commit` to the head of the branch its last landed request names
(rebasing its working tree like `graft rebase`) and sets its state to
`live`; a graft whose landing is not in that branch's history keeps its base
so its whole range is rebuilt.

`graft bud <src> <dst>` (virtual grafts only) asks graftd to journal the
source's pending writes, then in one transaction inserts the bud's `grafts`
row (state `created`, the source's base and backend) with copies of the
source's `delta`, `op_log` and `layer_refs` rows; then it pins
`refs/graft/<id>`, graftd mounts the bud, and its state becomes `live`. A
failure undoes every step. The bud's `.git` is created fresh on first use.

`graft ring` inserts a `rings` row and its `ring_delta` rows in one
transaction. `graft rewind` unmounts the graft (it refuses if the unmount
had to be lazy, or files are still staged), then in one transaction rings
the current state as `undo-<seq>`, appends a `rewind` op and replaces the
graft's `delta` rows with the ring's; graftd then remounts it.
