# 0075: A cloned dependency tree keeps the store its own marker names
Status: accepted

## Context

A field report (Astrix, `404khai/astrid`, macOS APFS, graft 0.3.0) created a
graft with `graft new presence-glass --from origin/main --clone-ignored
web/node_modules`. Every pnpm script in it failed:
`graft run presence-glass -- sh -c "cd web && pnpm exec tsc -b"` aborted with
`ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY`, because pnpm decided the cloned
modules directory was stale, wanted to purge it, and had no terminal to ask.
The only escape was calling `web/node_modules/.bin/tsc` directly. A
`.pnpm-store/` also appeared, which then showed up in `graft status`.

`--clone-ignored` copies the tree verbatim, markers included, which is what
pnpm needs: on the same filesystem, pnpm reads `node_modules/.modules.yaml`,
finds `layoutVersion`, `storeDir` and `virtualStoreDir` agreeing with its own
configuration, and runs nothing. Copying is not the bug — a plain `cp -a` of
the same tree behaves identically.

`storeDir` is the part a copy cannot keep true by itself. It is an absolute
path, and pnpm picks it per machine *and per filesystem*: `getStorePath`
probes whether it can hard-link from `$HOME` into the project, and where it
cannot — a project on another volume — it resolves its content-addressable
store to `<that volume>/.pnpm-store/v<store version>` instead. A graft lives
under `$GRAFT_HOME`, which is routinely a different volume from `$HOME`
(an external disk, a second APFS volume, a separate mount for the workspace),
so the resolved store is not the one the cloned marker names.

pnpm's `checkCompatibility` is a textual path comparison. A marker naming
`/Users/u/Library/pnpm/store/v10` against a resolved
`/Volumes/work/.pnpm-store/v10` is a mismatch, so `validateModules` purges the
modules directory — and `purgeModulesDirsOfImporters` refuses to do that
without a terminal unless `confirmModulesPurge` is false or `CI` is set, which
is exactly the reported abort. The `.pnpm-store/` in the report is the
volume-local store pnpm resolved.

Reproduced on Linux on current `main` with the repository on ext4 and
`GRAFT_HOME` on a tmpfs: `pnpm install --frozen-lockfile` inside such a graft
aborts with the reported error under pnpm 10.18.3, and `pnpm exec` does the
same once pnpm's pre-run dependency check is on. pnpm 12.11.2 resolves the
same wrong store and its pre-run install fails the same way. On one filesystem
nothing happens at all, which is why this only showed up in the field.

Integrate and Radar runs are worse: they give the command a home of its own
(`ScratchHome`, ADR 0055), so pnpm looks for its store under a directory that
is deleted when the run ends, and no clone can ever look installed.

## Options considered

1. **Rewrite `storeDir` in the cloned marker.** Cheap, and pnpm would then
   trust the tree. But the marker is the record of where those files were
   hard-linked from, and rewriting it says every package lives in a store
   that is empty. A later `pnpm install --offline`, or `pnpm store status`,
   would then be told the wrong thing — a lie about provenance, and one that
   serves wrong answers rather than failing loudly.
2. **Create a volume-local store and hard-link the packages into it.** No
   lie, but it copies or re-links a full store per volume: exactly the disk
   cost reflink grafts exist to avoid, paid before the first command runs.
3. **Name the store the marker names for the length of the run.** pnpm reads
   `store-dir` from `npm_config_store_dir` / `pnpm_config_store_dir`. The path
   is real, it contains the packages, and it is what the marker already says,
   so nothing is claimed that is not true. Verified on pnpm 10: with the store
   named, `pnpm install --frozen-lockfile` in the affected graft prints
   "Already up to date" instead of aborting, and `pnpm exec` runs no install.
   pnpm's cross-volume preference is a hard-link optimisation, and the graft's
   files are already materialised, so pointing at the home store costs nothing
   at run time.
4. **Set `CI=1` in every run.** pnpm treats `CI` as permission to purge and
   reinstall, which ends the abort — but it also changes the behaviour of
   test runners and every other tool in the run, whether or not a package
   manager is involved.

## Decision

Option 3, plus 4 only where it is the last resort.

- `graft run`, the integrate gate, the resolver and Radar checks scan the run
  root for `node_modules` with a package-manager marker (at most three levels
  down, `node_modules` recorded rather than searched) and, when every pnpm
  marker names the same store and that store is on this machine, add
  `npm_config_store_dir` and `pnpm_config_store_dir` to the run's environment,
  before the blueprint's environment, which still has the last word. A store
  the operator chose, in the environment already, wins.
- When the store the marker names is not on this machine, no honest path can
  make the tree trusted. There, a run with no terminal gets `CI=1`, so pnpm
  rebuilds the graft's copy instead of aborting on a prompt nobody can answer,
  and `graft run` says so on stderr. Root's copy is untouched; what is rebuilt
  is the graft's own tree, from the store or the registry. An interactive run
  gets nothing extra and pnpm's own prompt.
- Nothing is written into the cloned tree or the marker, so the delta and
  `graft status` are unchanged, and the volume-local `.pnpm-store` never
  appears: with the store named there is no fallback to resolve.
- `graft doctor` grew a `deps` line naming each dependency tree, its manager
  and version, its store and whether a graft there will keep it trusted
  (`dependency_trees` in `--json`).

## Consequences

A cloned `node_modules` from any pnpm version is trusted by scripts, by
`pnpm install` and by the gate, whatever volume the graft is on. npm and Yarn
need nothing: their markers record no absolute store path.

pnpm 12 still relinks a tree it cloned onto another volume on its first
pre-run install, because it also checks that the packages are its own links,
and that reinstall needs to write both the store and `/tmp`, which a confined
run does not allow by default. It reports the failed install and runs the
script anyway, so the command still works; a run that must install needs
`graft run --write <store> --write /tmp`.

A `node_modules` built as a `[[layer]]` carries the same problem in a
different place: the layer build has a scratch home of its own (ADR 0055), so
the marker it stores names a store under a directory that is deleted when the
build ends. This ADR does not change layer builds; such a layer is treated as
"store not on this machine" and rebuilt on first use.
