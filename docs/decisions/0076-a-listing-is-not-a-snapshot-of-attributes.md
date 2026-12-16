# 0076: A listing is a snapshot of names, not of attributes

Status: accepted

## Context

KHA-9: a `graft new --backend fuse` workspace corrupts what a build reads out of
it under sustained concurrent load. On merged main (`0be35ad`) a benchmark
matrix that builds a 24-crate Rust workspace in four FUSE grafts died in the
`rust` cell every time, in three different shapes:

- `rust-lld: error: undefined hidden symbol` while linking, with the symbol
  attributed to an object file the same build had just written;
- `Exec format error` running a test binary freshly built under
  `target/debug/deps`;
- `failed to build archive at …libc000-….rlib: failed to map object file:
  memory map must have a non-zero length`.

Two independent full runs on XFS reproduced it; the same cell alone, and a
four-cell subset, passed. Four concurrent `cargo build`s of the benchmark's
`rust` fixture in FUSE grafts on a 4-vCPU Linux box reproduce it in 2 of every
3–4 rounds, which is what this was fixed against.

Every symptom is the same thing seen by a different tool: **a file that holds
bytes is reported as zero bytes long, or as shorter than it is.** `memmap2`
refuses a zero length; `execve` on a file the kernel believes is empty is
`ENOEXEC`; a linker handed a truncated object file reports a missing symbol.

`DirListing` snapshotted each entry's resolved `Node` when the directory was
opened, and `readdirplus` answered attributes from that snapshot, caching the
attr in the listing as well (ADR 0059 chose `readdirplus` for speed and
computed attributes "per entry on demand"). A build creates an object file
empty and fills it in place, so a listing taken in that window holds
`Node::File { content: Blob(<empty>) }` for the file. The create's journaled
empty blob is a legitimate state; the size derived from it is correct when the
listing is made and wrong a millisecond later.

The trace that named it: instrumenting the pre-fix daemon and running ten
4-build rounds (six failed), every failing round had a `readdirplus` reply
answering `size=0` for an object file whose journal recorded 2520 or 2560 bytes
moments earlier — `c002` in the round that died on `libc002`, `c015`, `c019`,
`c000`, `c007`, `c012` in theirs, one to one. Fresh `getattr` replies were
correct throughout: the delta never held the wrong bytes, only the attribute
reply was stale.

## Options considered

1. **Shorten the attribute timeout** so the kernel revalidates sooner. Rejected:
   it does not make the answer right, it only makes the wrongness briefer, and
   it makes every walk pay more round trips.
2. **Keep the snapshot but report the size from the delta and the rest from the
   snapshot.** Rejected: two sources for one answer, and the same trap for
   whatever field is left behind (a file that became a directory, a tombstone
   that came back).
3. **Resolve each entry's attributes from the delta when the reply is made.**
   The listing keeps only what a name is: its inode and its type. Costs one
   `resolve` per entry per `readdirplus` reply, and one `stat` of a blob file
   per blob-sized entry.
4. **Resolve at reply time, and remember blob sizes by hash.** Blob files are
   content-addressed and immutable once installed, so a remembered size cannot
   go stale; it removes the per-entry `stat` that option 3 adds.

## Decision

Options 3 and 4.

- `DirListing` holds names, inodes and types. `dir_entry_plus` (the
  `readdirplus` path) and `readdir_plus` resolve the entry's path against the
  delta at the moment of the reply, and take the entry's *kind* from the same
  answer, so a name that became a directory since the snapshot is replied as
  one. A name that has gone entirely answers `ENOENT`, which the kernel treats
  as "skip this entry", so `readdirplus` skips it and carries on instead of
  failing the whole reply.
- `GraftView` remembers blob sizes by hash (`blob_sizes`), since a blob file is
  immutable: `attr_of_node` no longer `stat`s the same blob once per listing.

The invariant this restores: **an attribute reply describes the file as the
delta has it now.** A build tool's create-then-write is a sequence in which the
size changes, and nothing may answer for an earlier step in it.

## Consequences

- `a_listing_answers_the_sizes_the_files_have_now`
  (`crates/graft-fs/tests/view_writes.rs`) opens a listing while a file is the
  empty file a create journals, writes 4 MiB through the view, and asks the
  listing for the entry's attributes. Before this change it answers 0; after, 4
  MiB.
- `reads_hold_while_other_threads_write`
  (`crates/graft-fs/tests/fuse_backend.rs`, FUSE job) is KHA-9's reproduction
  under load: four threads filling 1 MiB files in place in one directory while
  six walkers list that directory and read every completed file back byte for
  byte, each writer also reading back what it just wrote after listing the
  directory. Against the code before this change it fails 6 runs of 6 with
  "its writer sees size 0 not 1048576"; after, it passes 5 runs of 5. The whole
  FUSE suite (`--test fuse_backend`, 12 tests) passes repeatedly.
- Four concurrent `cargo build`s of the `rust` fixture in FUSE grafts: 9 of 20
  rounds failed before, 30 of 30 pass after.
- Cost: `ls -lR` pays, `find` and `rg` do not. Six alternated A/B rounds on the
  medium fixture (20 000 modules plus 10 000 `node_modules` files), each cell a
  fresh FUSE graft, the order reversed every round so neither side always runs
  second (whatever runs second pays for the first's page cache):

  | workload | before (median, spread) | after (median, spread) |
  | --- | --- | --- |
  | `ls -lR` | 0.48 s (0.35–0.51) | 0.52 s (0.40–0.61) |
  | `find -type f` | 0.16 s (0.12–0.19) | 0.16 s (0.12–0.21) |
  | `rg -c TODO` | 0.45 s (0.44–0.53) | 0.45 s (0.44–0.51) |

  `ls -lR` is the workload that asks for every entry's attributes, so it is the
  one that now resolves them per reply: about 8% on this fixture, with spreads
  that overlap. An earlier non-alternated run appeared to show 45%; that was
  the second slot paying for the first, not the change.

  If a later phase needs those milliseconds back, a listing may cache an
  attribute together with the delta's op version and the knowledge that no
  staging file exists for the inode: attributes are a function of those two,
  and a version counter on `Delta` is what it would need.
- No on-disk format changed. Nothing in the read path of file *contents*
  changed: this was an attribute-reply defect, and the delta and the blob store
  were correct throughout.
