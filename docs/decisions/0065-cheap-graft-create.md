# 0065: A graft's creation costs what its tree costs, not what its bookkeeping does

Status: accepted

## Context

Creating a graft is the operation that has to beat `git worktree add` outright
(KHA-1). The committed baseline (`bench/results/linux-x86_64-{xfs,ext4}-2026-12-15`)
found two losses on the same fixture — a 1k-file Node repo whose `graft.toml`
declares a `node_modules` layer:

- **First-agent creation is 3.8x a worktree's** (0.50 s against 0.13 s on XFS).
  Later agents are faster than a worktree (0.08 s against 0.11 s).
- **Creation peaks at 103 MB RSS against 5.5 MB** (19x), and prune at 13 MB
  against 4.6 MB.

Attribution (measured before any change, release build, loop-mounted XFS and
ext4, `%M` from GNU `time` and `VmHWM` at each step of the create path):

| Step | Small Node fixture | tree-100k |
| --- | ---: | ---: |
| `npm ci` alone, as its own process | 93 MB peak, 0.30 s | — |
| Graft's own peak during `graft new` | 15 MB | 102 MB |
| `git worktree add` | 5.5 MB, 0.13 s | 435 MB |

So 93 of the 105 MB is the package manager's own node process, which `graft new`
runs in-band: GNU `time` reports the peak of the whole process tree. Graft's own
footprint on that fixture is 15 MB, and on large trees a graft is already 4.5x
lighter than a worktree. On tree-100k the 88 MB of heap came from four
per-entry structures built for the copy: a `BString` and `PathBuf` per file in
the job list, a `HashMap` of Root's whole index, a stat vector written twice,
and an index serialised to memory, decoded and written again.

The first-agent gap is mostly the install too: 0.30 s of the 0.47 s cold create
is `npm ci`, 0.04 s is the checkout, 0.05 s is linking the built layer back into
the graft, and the remainder is graft's own bookkeeping.

## The fair comparison

The baseline's two losses on that fixture compare `graft new`, which builds the
layer, with `git worktree add`, which does not — a worktree agent cannot run
`npm test` either until it runs its own `npm ci`. Measured on the same volume,
five alternating rounds, peak RSS of the whole process tree and wall time until
the test suite can run (and a check that `npm test` then passes):

| fixture | `graft new` (layer build included) | `git worktree add` + `npm ci` |
| --- | ---: | ---: |
| small (1k files) | 0.50 s, 102.7 MB | 0.46 s, 91.4 MB |
| medium (30k files) | 2.20 s, 199.6 MB | 2.31 s, 188.9 MB |

So the 3.8x and the 19x are artefacts of comparing an end state with a step:
against a worktree that has done the install its tests need, creation is at
parity in time (9% behind on `small`, 5% ahead on `medium`, inside the spread
of both) and about 1.1x in memory. What is left of the memory gap is graft's
own client, 15 MB against `git worktree add`'s 5.5 MB; `npm ci`'s 93 MB is the
same on both sides.

## Options considered

1. **Defer layer builds to the background** ("lazy", or "parallel with the first
   commands"): `graft new` would return before `node_modules` exists and the
   commands that need it would wait. It makes creation 0.08 s and 15 MB, and it
   was rejected because the environment would silently be incomplete: an agent
   given the path by `graft path` or by the MCP `graft_new` tool runs `npm test`
   in its own shell, not through `graft run`, and would see a missing directory
   rather than a wait. Turning a fast, correct create into a fast, sometimes
   broken one trades a metric for a guarantee.
2. **Build the layer in a second checkout created in parallel with the graft's**
   so the install overlaps the copy. Measured on this machine: the build cannot
   start before its own tree exists, so on the small fixture it saves at most
   the 36 ms checkout while paying for a second one, and on the medium fixture
   (0.85 s copy, 1.07 s build, contended) it is slower than the sequence. The
   overlap only wins where the copy is much cheaper than the install, which is
   exactly where the absolute cost is smallest.
3. **Keep the install in-band and stop paying for bookkeeping that is not the
   copy**: borrow paths from the index instead of owning them, match Root's
   index with one merge walk instead of a map, write each stat once, stream
   files written from objects through fixed buffers, and serialise the index
   once instead of twice.

## Decision

Option 3. `graft new` still returns only when the graft and its layers are
complete; the install is the package manager's cost and is reported as such.
Inside the checkout path:

- A `Job` borrows its path from the graft index and carries only the stat
  Root's index holds for its clean copy, so planning a graft allocates nothing
  per file.
- Root's index and the graft's index are both in path order, so a single merge
  walk matches them; the `HashMap` of Root's whole index is gone.
- `materialize` returns one `(position, stat)` vector which the caller applies
  to the entries in order, replacing the `Vec<Option<Stat>>` the stats were
  copied into.
- Files whose contents come from an object are streamed through 64 KiB
  buffers, so peak memory follows the buffer, not the file.
- The final index — entries, cache tree, checksum — is streamed into the index
  lock file through a hasher and committed, instead of being serialised to a
  buffer and decoded back into a `File` that only the virtual backend uses.

### Decision: deferred install rejected, 2026-12-16

Grafter ruled on the open question in favour of the current behaviour: a graft
is complete when `graft new` returns. The install stays in-band. The fair
comparison prices deferring it at about 11 MB and 0.30 s on the first agent,
and that is not worth an agent meeting a half-provisioned tree — one that runs
`npm test` in its own shell, as an agent given the path by `graft path` or by
`graft_new` over MCP does. Option 1 stays rejected, not deferred.

## Consequences

- Creation's peak memory at 100 000 files drops from 102 MB to 66 MB (36%),
  at 10 000 files from 23 MB to 19 MB, and on the 30 000-file Node fixture
  from 32 MB to 25 MB. What remains is one entry per file for the base tree's
  index, one for Root's index and one for git's cache tree: Git's own format,
  which `git status` in a graft depends on (`TREE`, ADR 0012). Graft's create
  is no longer dominated by its own bookkeeping.
- A file written from an object store is held once instead of three times:
  799 MB to 276 MB, 0.55 s to 0.26 s for a 256 MiB blob. One copy is still the
  object's size, because gix hands a blob back whole; streaming the
  decompression too is a separate change.
- Creation is 4-12% faster on the fixtures where the tree work dominates; at
  100 000 files the difference is inside this VM's run-to-run spread, and the
  copy itself is now what `graft new` costs. The first agent on a Node repo
  still pays its package manager (0.30 s of 0.43 s, 93 MB of 103 MB), and that
  is named in the report rather than hidden.
- The ranked losses stop being losses once the comparison includes the
  install: see "The fair comparison" above. What remains is graft's 15 MB
  client against git's 5.5 MB, and a `graft new` that builds its layer in-band
  because a worktree that has not run `npm ci` is not usable either.
- Prune's 13 MB does not scale with the tree and is a fixed floor: 5.1 MB of
  resident code for a 25 MB binary, 6.2 MB to open Root (gitoxide and SQLite
  pages; peak heap is 0.4 MB), and 1.3 MB for the lost-work check.
  `git worktree remove`'s 4.6 MB is a small C program opening one repository;
  beating it would mean not being the graft CLI.
- The virtual backend keeps `with_cache_tree`, which needs the decoded index in
  memory; only the checkout path writes once.
