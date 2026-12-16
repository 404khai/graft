# 0073: Say which graft wrote a Root, and whether this binary can open it
Status: accepted

## Context

A Root is one SQLite database under `$GRAFT_HOME`, shared by every agent on a
machine. Opening it applies every pending migration, and migrations are
one-way: once a newer graft has moved a Root forward, an older graft refuses
it. On one machine that is easy to end up with — an agent upgrades graft for
one task, another agent (or a script, or a Homebrew upgrade that lands halfway
through a loop) is still on the old version.

The field report behind this ADR (Astrix, ASTR-1, on 0.2.1) ran into the
consequences twice:

- Nothing said a newer schema existed. `graft doctor` printed no schema at
  all: `--report`'s bundle carried `schema_version` per Root, but the printed
  report and `doctor --json` did not, and `list_roots` silently *skips* a Root
  it cannot open, so a Root written by a newer graft was invisible to doctor
  entirely — including in the bundle a bug report would attach.
- The refusal that did exist was attached to the wrong thing. `graft root` and
  `graft ls` in such a repository said "is not registered as a Root; run
  `graft init` first", because `locate` finds Roots through `list_roots`,
  which drops the unreadable one. That message is false, and following it is
  how a user talks themselves into a second Root.
- Going the other way was silent: opening an older Root migrated it at
  `tracing::debug!` and said nothing on any surface a person sees. A user who
  then ran their old binary got a refusal with no way to connect it to what
  had happened.
- Nothing recorded *which* graft wrote a Root. Two releases can share a
  schema, and after a migration the schema alone cannot say whether the
  binary in hand is the one that moved it.

## Options considered

1. **Add the writer version as a column in `roots`.** Natural place, one
   migration (schema v12). Rejected: recording it would itself become the
   one-way step that breaks 0.3.0 for every Root this build merely *opens*,
   which is a large blast radius for a diagnostic.
2. **Map schema version to release in code** (`11 → 0.3.x`). No write, but the
   table is another thing to keep true forever, and it cannot say which of
   several releases sharing a schema actually wrote the Root.
3. **A sidecar file next to the database** (`written-by`), written when the
   version or schema differs from what it records. Additive, invisible to
   older binaries, no migration, and never load-bearing: a missing or corrupt
   file degrades to "no writing graft recorded".
4. **Refuse to open a Root that needs a migration unless `--migrate`.**
   Honest, but it turns every upgrade into a manual step for every agent, and
   every command would need the flag. Rejected: the brief is to nudge, not to
   gate.
5. **A network check for a newer graft.** No updater exists in the repository
   (releases are cut by CI and installed by Homebrew or `install.sh`), so
   adding a version-available check would be the first piece of one. Out of
   scope; this ADR is about what is already on disk.

## Decision

- **Option 3.** `$GRAFT_HOME/roots/<root-id>/written-by` holds `version`,
  `schema` and `opened`; the graft that opens a Root records itself when the
  record is stale. Format version 23, no migration.
- `graft-store` gains a read-only inspection API (`inspect_roots`, `inspect`)
  that reads `PRAGMA user_version` and the `roots` row through a read-only
  connection: it never migrates, never takes the write lock, and reports a
  database it cannot read with its error instead of dropping it.
- `graft doctor` prints every registered Root with its schema, the graft that
  wrote it and what the comparison means: current, older (the next command
  that opens it migrates it, one way, and the writing graft will no longer be
  able to open it), or newer (this graft cannot open it; upgrade).
  `--json` carries `roots[].schema_version`, `standing` and `written_by`.
  A Root the doctor was pointed at — or one under the directory it was
  pointed at — that this graft cannot open makes doctor exit non-zero,
  exactly as any other thing that stops Graft working there; a newer Root
  elsewhere on the machine is reported but not fatal.
- `graft doctor --report` keeps such a Root in its bundle rather than omitting
  it — that is the Root the report is usually about.
- The command that migrates a Root says so once on stderr, naming the schema
  it came from and the graft that wrote it.
- `locate` reports a Root it cannot read as what it is (schema too new, with
  the writer and the upgrade instruction) instead of "not registered".
  `StoreError::SchemaTooNew` carries the recorded writer for the same reason.

## Consequences

- One more small file per Root; older graft binaries ignore it, and nothing
  reads it except reporting.
- `graft doctor` reads every Root's database. Read-only connections to a WAL
  database may create `-shm` while they read; nothing is written to the
  database and no migration runs.
- Doctor's exit code now depends on the Root's schema. Scripts that only want
  the platform report should use `--json` and read `healthy`.
- Which version last opened a Root is now knowable after the fact, so a
  refusal can name the graft to install rather than a bare schema number.
- A Root whose `roots.path` cannot even be read (a truly unreadable database)
  still falls back to the "not registered" wording, because `locate` has no
  other way to tie the directory to the repository.
