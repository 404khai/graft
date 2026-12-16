# 0068: A landing settles the client's writes before it reads them

Status: accepted

## Context

ADR 0067 fixed a journal sync that could take the handle a write was landing
through, and recorded the gap that fix left open: Integrate and `graft land`
build their change set from a graft's delta, and a write the virtual filesystem
*client* has not flushed yet is in the mount and not in the delta. Landing then
commits a change set that is missing that file — silently, in the one operation
whose whole job is to carry an agent's work into git history.

Two clients can hold such a write:

- **The macOS NFS client.** NFS version 3 has no close, and the client keeps
  dirty pages of its own. `write(2)` copies into that cache and returns;
  graftd is sent the bytes later. Measured in the failure that started this
  (ADR 0067): the count in `conformance::concurrent_writers` read a
  `README.md` rewrite that had not reached graftd at all.
- **graftd's own staging file.** On FUSE a write reaches graftd immediately,
  but graftd journals a file when it is flushed or closed. A file that is
  still open is in the delta only as its create-time row: an empty file.

The second is the easier one to see, and it is a Linux test:

```
std::fs::File::create(graft/pending.txt); write_all(b"still open\n")   // still open
backend.diffs(name)   before: Some("")     // the empty file the create journaled
backend.sync(name)    before: Some("")     // Mounted::sync was `Ok(())`: "the
                                           // kernel flushes FUSE files on close"
```

## Options considered

1. **Land from the mount instead of the delta** (`git diff` inside the graft).
   The mount is the only thing that sees every write, so this closes both
   holes by construction. Rejected: it makes landing depend on running git
   over a virtual filesystem (the exact cost ADR 0059 and #110 spent effort
   removing), needs an index that can disagree with the delta, and would
   change what Integrate does for reflink grafts too.
2. **Refuse to land when the backend cannot prove a settled view.** Honest,
   but it would refuse every land on macOS (the client can never prove it),
   which is worse than the bug for the one platform that uses this backend.
3. **Settle where the change set is decided.** Make the client write back,
   then journal what graftd holds, then read the delta. Chosen.
4. **Settle on every delta read.** A status would then cost a machine-wide
   flush on macOS. Rejected: `graft status` is called far more often than it
   decides anything, and a lag is not destructive there.

## Decision

- `GraftView::journal_staged` journals every file that has a staging file
  without closing anything, and both mounts' `sync` call it — the FUSE mount,
  which used to answer `Ok(())`, and the NFS mount, which releases its write
  handles as before. So `graft status`, `graft diff` and Integrate all see
  what an *open* file has been written with, on both platforms.
- `graft_fs::settle_client_writes(kind)` writes back what the client holds:
  `sync(2)` for the NFS backend on macOS, a no-op otherwise (the FUSE client
  hands graftd each write as it is made, ADR 0061).
- The CLI settles only where a whole change set is decided:
  `virtual_grafts::diffs_settled`, used by Integrate's and `graft land`'s
  change set and by prune's work-at-risk check. It runs *before* the daemon
  sync, so the order is: client writes back, graftd journals them, the delta
  is read. A failure to settle is an error rather than an incomplete landing.
- `graft status` and `graft diff` keep the cheap path: they do not flush the
  client, so on macOS they can still be a moment behind a write that has not
  been written back. That is the pre-existing behaviour of ADR 0009.

## Consequences

- `a_sync_journals_a_write_to_an_open_file` (`crates/graft-fs/tests/
  fuse_backend.rs`) fails before this change with the delta holding `[]` where
  the file was written `still open\n`, and passes after. It also checks that a
  write made *after* a sync still reaches the delta, so journaling at a sync
  point does not close the file under its writer.
- `a_write_in_an_open_file_is_landed` (`tests/e2e/virtual_grafts.rs`) writes
  to a file and leaves it open, lands the graft, and asserts the landed commit
  carries the bytes. On macOS this is the NFS half end to end. Note honestly:
  on Linux it passed before the change too, because the kernel had already
  written the page back by the time `integrate` ran, so it guards the wiring
  rather than proving the defect.
- Cost. `journal_staged` returns immediately when nothing is staged, so a
  `graft status` that has no writer to see is unchanged. Measured on this
  4-vCPU Linux box, `graft status` on a FUSE graft, ten runs, three runs each
  configuration, release build off a debug binary:

  | status ×10 | before | after |
  | --- | ---: | ---: |
  | nothing open | 105–166 ms | 121–145 ms |
  | one file open and being written | 171–248 ms | 181–241 ms |

  The spread between runs of one configuration is wider than the gap between
  configurations, so the sync point costs nothing measurable. On macOS,
  `settle_client_writes` calls `sync(2)`, which writes back every dirty buffer
  on the machine, not only the graft's: a landing or a prune pays whatever the
  rest of the machine has not flushed. That is why status and diff do not call
  it, and it is the price of the only barrier macOS offers.
- Nothing on disk changed. The op log gains `write` rows for open files at
  sync points, which is what `graft fsck`'s replay already expects.
