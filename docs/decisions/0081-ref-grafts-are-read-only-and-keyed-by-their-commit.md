# 0081: Ref grafts are read-only and keyed by their commit
Status: accepted

## Context

The Astrix (ASTR-1) field report on Graft 0.3.0, and KHA-11: a studio thread
suspected two Playwright failures were pre-existing rather than its own. It
created a pristine graft with `graft new baseline-main --from origin/main
--clone-ignored web/node_modules`, ran the suite in both trees, and compared
the two logs by hand. The question it was really asking — *is this failure
mine?* — took a dozen tool calls and a human reading two logs.

Two things were missing. A workspace is the wrong object for a baseline: it
has a delta, it appears in Radar and `graft ls`, it can be integrated by
accident, and creating it with `--from` gives no way to tell "the baseline I
already have for that revision" from "another copy of it". And nothing
compared two runs: exit statuses and failing test names were read by eye.

## Options considered

- **Read-only by convention.** Document that a baseline graft should not be
  written to, and refuse the CLI commands that change a graft. Rejected:
  the thing that writes into a baseline is not `graft`, it is the test
  command the whole feature exists to run, plus `git`, `cargo`, `npm` and
  an agent's editor. A convention that the kernel does not enforce is a
  suggestion.
- **Read-only by permissions.** A reflink graft whose files are mode 0444
  and whose directories are 0555. Rejected: the owner is the same user, so
  one `chmod` undoes it, and a `git` command that rewrites `.git` would
  meet no refusal at all.
- **Read-only by a virtual view with no writer.** A graft served lazily by
  graftd, with no delta and therefore no writer, refuses every write,
  rename, create and delete with `EROFS` in the daemon. Chosen: it is the
  same guarantee the sandbox gives a confined process, it is what the
  virtual backend already does when a view is made read-only
  (`GraftView::new`), and it costs a mount and no files.
- **Key the ref graft by the ref name** (`ref-origin-main`) so it is
  recognisable. Rejected: a moved ref would then silently serve different
  content under a path someone is already holding, and two threads asking
  for `origin/main` a minute apart would disagree about what it contains.
  Keyed by the resolved sha, a moved ref yields a new path and the old
  graft stays exactly what it was.
- **Represent a ref graft as a new `GraftState`.** Rejected: the state
  column is a closed set that older binaries parse strictly, so a new value
  is a breaking on-disk change for a distinction that is orthogonal to
  lifecycle. `kind` is a separate column with a default, so an older binary
  reading a v13 database sees ordinary live grafts — wrong only in that it
  would let them be written, which is why the CLI and graftd both check
  `kind`.
- **Compare by running both sides in place.** Rejected for the pristine
  side: a command that writes inside its own tree (coverage files, build
  output, a snapshot) would be refused there and accepted in the user's
  graft, and that asymmetry would be reported as "yours". The pristine side
  runs in a disposable writable copy of the ref graft instead, with the
  same commit, layers and overlays, thrown away afterwards.

## Decision

`graft ref <rev>` serves a revision as a ref graft:

- **Identity is the resolved commit.** The name is `ref-<first 12 of the
  sha>` and the record points at that commit, so a second call finds it and
  prints the same path at once, and a ref that has moved makes a new graft.
  A stale one is reclaimed with `graft prune`.
- **Read-only is the kernel's job.** The graft mounts as a virtual view with
  no writer, so every mutating operation is refused: `EROFS` through FUSE,
  and `EACCES` through the macOS NFS client, which reports the server's
  `NFS3ERR_ROFS`-class refusal for some operations that way. Either is a
  refusal and nothing lands; the tests accept both on macOS and only
  `EROFS` on Linux, and check the contents are unchanged as well. Its `.git` is built
  once by graftd under the graft's own directory and then served read-only,
  so reading history works and `git status` fails as it would in any
  read-only checkout.
- **Everything that changes a graft refuses it by name**, before touching
  the tree, with `graft_read_only` and a way forward: `run`, `claim`,
  `bud`, `ring`, `rewind`, `materialize`, `import`, `rebase`, `integrate`
  and `land`. `prune` is allowed: a ref graft holds no work.
- **It is not a live graft.** Radar, the forecast, `graft ls`'s graft
  table, `graft status` with no name and integrate's overlap count skip
  `kind = 'ref'`; `graft ls` lists ref grafts in their own section.
- **Layers are shared, overlays are read-only.** The layers of `graft.toml`
  at that commit come from the layer cache, built once if missing, so a ref
  graft of a revision an agent already works on costs neither a build nor a
  copy. `--clone-ignored` serves git-ignored directories of Root's working
  tree as read-only overlays in the same view, for the `node_modules` a
  repository never declares as a layer.

`graft compare <name> [--against REF] -- <cmd>` runs the command in the
graft and in a disposable writable copy of the ref graft, under the gate's
confinement (ADR 0053): a write policy of its own tree plus a home and
`TMPDIR` of its own, the same shell, the same environment. Both exit
statuses and a normalised failure signature are captured, and the verdict
is one of `pre-existing` (both fail identically), `yours` (only the graft
fails), `fixed` (only the ref fails), `both pass`, or `different` (both
fail, on different failures) — a fifth case, because reporting differing
failures as pre-existing would be a guess. Exit status is 0 exactly when
the graft adds no failure.

The normaliser replaces timing figures, the two absolute tree paths, the
home and temp directories, hex addresses, dates and test line numbers.
Nothing else is touched: the same command's textual output is compared as
it is. A failure that names no test falls back to comparing the whole
normalised output, and two failures with no shared name are never called
pre-existing.

`graft diff --against <ref>` lays the graft's delta over that revision
instead of its recorded base, for reviewing a delta against a pristine
tree.

Schema v13 adds `grafts.kind`, `grafts.ref` and `grafts.overlays`, and
format version 25 records it; every migration is additive.

## Consequences

- `graft ref origin/main` is one line on stdout, so `B="$(graft ref
  origin/main)"` composes; the second call costs a store read and a mount
  that is already there.
- A ref graft needs a virtual filesystem: fuse on Linux, nfs on macOS. On a
  platform with neither, `graft ref` refuses rather than pretending a
  writable checkout is a baseline.
- Reads through a ref graft pay the virtual backend's read tax, so a suite
  run in it is slower than in a reflink graft. `graft compare` reports both
  durations and never makes timing part of a verdict.
- A command that needs the blueprint's ports, services or environment gets
  them in the graft and not in the pristine copy, which is what layers
  alone provide. `graft compare` says so on stderr whenever the graft has a
  blueprint, so a failure naming a missing service is not read as the
  user's.
- The disposable copy is a `cmp-<hex>` graft created and pruned around the
  comparison. If the process is killed mid-run it is left behind, and the
  next `graft compare` prunes nothing automatically: `graft prune <name>
  --force` removes it. It is named so `graft ls` makes it obvious.
- `--clone-ignored` overlays are read from Root's working tree at mount
  time, so a directory that is later deleted simply stops being served; the
  graft's record still names it, and asking for the same commit with
  different overlays is refused rather than silently serving something
  else.
- Radar gains nothing: a ref graft holds no changes, and excluding it is
  what keeps the overlap index about workspaces.
- Tests: `a_ref_graft_is_read_only_in_the_kernel`,
  `ref_prints_one_path_and_finds_it_again`,
  `a_moved_ref_is_a_new_graft_and_the_old_one_stays`,
  `every_command_that_changes_a_graft_refuses_a_ref_graft`,
  `compare_says_whose_failure_it_is`,
  `a_failure_on_both_sides_is_pre_existing`,
  `the_verdict_is_available_as_json`,
  `compare_runs_the_pristine_side_in_a_writable_copy`,
  `compare_leaves_no_disposable_copy_behind`,
  `compare_refuses_a_ref_graft_as_the_workspace`,
  `diff_against_shows_the_delta_over_a_pristine_base`,
  `clone_ignored_directories_are_served_read_only_from_root`,
  `a_ref_graft_is_not_a_live_graft_for_radar`,
  `a_ref_of_a_revision_that_does_not_exist_is_refused_by_name`,
  `diff_against_needs_a_named_graft`, plus unit tests for the normaliser,
  the signature extractor and each verdict.
