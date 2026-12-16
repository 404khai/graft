# 0061: Journal only bytes graftd already has

Status: accepted

## Context
`conformance::concurrent_writers` — eight writers, four hundred files, then a
read of every file back and a count of the delta's rows — failed intermittently
on real hardware. The macOS NFS job failed it once on #99 with 400 change rows
against 401. On #110 it failed with zeroed file contents (`"\0\0\0\0"` read
back for `"0:27"`) about three runs in five. Both were read as runner noise the
first time, and the second time the only change that seemed to matter was two
`stats::record` calls on the `getxattr`/`listxattr` path — which cannot corrupt
a read. A ~20 % failure rate over the five runs per configuration of that
bisect leaves a one-in-three chance of five clean runs, so the correlation was
noise.

A trace of the failing run (procedure-level logging of `create`, `write`,
`flush`, `release` and every journaling decision, on Linux FUSE under two-core
pinning, where the suite failed 2 runs in 10) shows one file's whole life:

```
create   ino=97 staged=96 path="t7-11.txt"        journaled: the empty file
write    fh=96 ino=97 off=0 len=4 data="7:11"     the bytes reach graftd
finalize ino=97 staged=96 path="t7-11.txt" worklen=Ok(0)   ← the close's copy
release  fh=96 ino=97 staged=96 opens_left=1      retired with nothing in it
```

The close reached graftd while the write was still landing. `finalize` swapped
`dirty` to false and copied the staging file for journaling without any
synchronisation against `GraftView::write`, which writes into that same file
under no lock at all: the copy saw the empty file, the delta kept the empty
file, and the bytes were then dropped when the staging file was retired. A
read afterwards answers size 0 or a zeroed page, which is the `"\0\0\0\0"`.

Two separate defects made that possible:

- **Writes and journal copies were not ordered.** Nothing stopped a copy from
  straddling a write, and a write that landed after a copy left `dirty` false,
  so it was never journaled.
- **#110 turned on `FUSE_WRITEBACK_CACHE`.** With it the kernel acknowledges a
  write once it is in the page cache, so the data reaches graftd later, from
  writeback. The kernel does try to finish that before `FLUSH`
  (`write_inode_now` in `fuse_flush`, and again in `fuse_release` "because
  dirty pages might remain … due to writes racing with the close"), but a
  daemon that keeps its own copy of the tree is then trusting kernel internals
  for a guarantee it has to make itself.

The NFS adapter had a third, narrower way to lose a file's bytes. NFS version 3
has no close, so grafts keep one write handle per inode and release it — which
journals the file — once it goes idle. `NfsFs::create` inserted its handle into
that table with `insert`, so a write that opened the inode in the window
between `create` returning and the insert replaced the tracked handle. The
dropped handle was never released, so the view's open count never returned to
zero and the file was never journaled: `concurrent_writers` then saw 400 change
rows instead of 401. `release` journaled only on the *last* close, so a lost
handle meant lost bytes rather than a late row.

## Options considered
1. **Keep writeback caching and rely on the kernel finishing writeback before
   the close.** Cheaper if it worked: the kernel does call `write_inode_now`
   from both `flush` and `release`. But the kernel's own comment admits dirty
   pages can outlive the close, and a write that arrives after `RELEASE` finds
   no handle: graftd answers `EBADF`, the kernel marks the mapping with an
   error, and the delta keeps the old bytes. A silent hole in the one thing a
   graft promises.
2. **Journal on an idle timer instead of at close** (as the NFS adapter
   already does). Would let late writeback land in a staging file that is still
   alive. But `graft diff`, `graft status` and Integrate would then lag the
   filesystem, which is the opposite of what the delta is for.
3. **Order writes against journal copies, and journal on every close.** Keeps
   the delta exact at close whatever the backend does with handles.
4. **Do not use `FUSE_WRITEBACK_CACHE`.** Costs nothing measurable (below) and
   removes a class of "the kernel has bytes graftd does not".

## Decision
Options 3 and 4, together.

- A staging file has a `bytes` mutex. Writing into it, truncating it and taking
  the copy that gets journaled all hold it. The copy therefore never straddles
  a write, and a write that lands after the copy sets `dirty` again and is
  journaled by the next copy.
- `GraftView::release` journals on every close, retiring the staging file only
  on the last one. A backend that loses a handle now records the file's bytes
  late instead of never — which is exactly what the NFS table bug did.
- The NFS write-handle table moved to `nfs_handles.rs` as its own type, with
  `track` handing back a second handle instead of dropping the first, and with
  tests that run on every platform (`NfsFs` cannot be mounted off macOS, and
  that lack of coverage is why this lived).
- `FUSE_WRITEBACK_CACHE` is gone from the negotiation, with a comment saying
  why so it is not added back as an optimisation.

Measured on 2026-12-16 (4 vCPU cloud VM, kernel 6.1.158, in-process FUSE
mount, release build, 3 runs each, median where the spread allows):

| workload | with writeback cache | without |
| --- | ---: | ---: |
| 20 000 × 100 B writes through one fd | 363–372 ms | 220–484 ms |
| 2 000 × 1 KiB create+write+close | 851–1 158 ms | 773–959 ms |
| 2 000 append+close cycles on one file | 1.03–1.53 s | 1.04–1.09 s |

The cache bought nothing measurable on these workloads — the spread between
runs of one configuration is wider than the gap between configurations — so
the correctness argument did not have to be weighed against speed.

## Consequences
- `closing_a_file_journals_every_byte` (`crates/graft-fs/tests/fuse_backend.rs`)
  writes 1 600 files from eight threads and asserts every one of them is in the
  delta, byte for byte. On the code before this change it fails 3 runs in 3,
  losing one file each time; after it, 3 runs in 3 pass. `concurrent_writers`
  in the shared conformance suite covers the same ground for every backend.
- `a_modified_file_is_journaled_with_another_handle_open` (`src/nfs.rs` tests)
  reproduces the 400-vs-401 failure without a mount: a file written with an
  extra handle open had no change row at all (`left: None`) before this change.
  It runs on Linux CI as well as macOS, so the NFS adapter's write path is
  covered where the tests are cheap.
- Write throughput is unchanged in the workloads measured. An agent doing many
  small writes to one open file pays the same as before; nothing here closes
  the 35–55× gap to a local file, which still needs `FUSE_PASSTHROUGH`
  (Linux 6.9+) as ADR 0059 concluded.
- A staging file's bytes are now copied under a per-file lock, so two writers
  of the same file serialise for the duration of one journal copy. That is one
  file's copy, not the store.
- No on-disk structure changed.
