# 0067: A journal sync must not take a write that is landing

Status: accepted

## Context

`conformance::concurrent_writers` failed a third time, on graft#119 — a
checkout-path performance PR that touched nothing in the NFS adapter. The
macOS `nfs tests` job failed `passes_the_conformance_suite` at
`conformance/mod.rs:271` with `left: 400, right: 401`, and passed when the
attempt was rerun. ADR 0061 had already fixed two ways to lose a write; a
repeat after that fix means either a third path or a test that can be
honestly right with 400.

The log carries one fact that decides a lot: the 400 files were each read
back through the mount, with the right bytes, *before* the count. Reading a
file through the mount needs a filehandle, so every one of the 400 created
files had its CREATE delivered, and a CREATE journals a row (`Op::Write`
with kind `Create`) before it is acknowledged. The 401st path, `README.md`,
is a base file that all eight threads rewrite: it has no create row, so its
row exists only once a write to it is journaled. For `README.md` to be
missing at the count, no operation for it can have reached graftd before
`diff` ran, because `diff` → `diffs` → `sync` releases every write handle
the adapter holds — including a handle the O_TRUNC `SETATTR` opens on its
own — and releasing a handle journals the file. So the count raced a write
that was still in the client's page cache: NFS version 3 has no close, and
`write(2)` returning only means the bytes are in the client's cache.

Enumerating how a write reaches the delta turned up a genuine third path
besides. Every write must pass through a handle the adapter tracks per
inode. The adapter's procedures pick that handle up (`NfsFs::writer`), then
use it (`GraftView::write`, or `setattr` on a size change). A journal sync
takes *every* handle it finds idle — and "idle" was a timestamp, not "nobody
is using it" — so a sync landing between the pickup and the write removed
the handle, and the write then failed with `EBADF`:

```
let fh = fs.writer(ino, false)                       // the WRITE handler's first step
fs.release_idle(Duration::ZERO)                      // `graft diff`/`status`/prune's sync
view.write(fh, 0, b"payload")                        // the write itself
→ PROBE write after sync: Err(Errno(9))
→ PROBE journaled: None                              // no change row at all
```

`graft status` while an agent writes is an everyday operation, so this was
silent data loss in the product, not only a hazard in the test. A sync that
takes a handle in the middle of its own write is the same failure seen from
the other side: the write lands in a staging file that has already been
retired, and the reply is success.

## Options considered

1. **Treat it as the runner.** It is the third occurrence with the same
   shape, and one green rerun after each. Rejected: a rerun is not evidence.
2. **Fix only the test** (wait for the delta instead of counting at once).
   Would have kept a proven lost-write path in the adapter.
3. **Fix only the adapter.** Would have left a test asserting something NFS
   cannot promise, which fails whenever the runner's writeback is slow.
4. **Both**, each explained by the mechanism it closes. Chosen.

## Decision

- **A handle a procedure is using is not idle.** `NfsHandles` records how
  many procedures hold each handle (`begin` / `end`), and `take_idle` only
  takes handles with none. `NfsFs::writer` returns a `Writer` guard that
  marks the handle in use for exactly as long as the write or the `setattr`
  takes, so a sync in between skips the file and journals it on its next
  idle period. Making "in use" a property of the handle, rather than a
  longer idle window, is what makes the race impossible instead of rarer.
- **The conformance suite waits for the delta, bounded.** A virtual
  backend's delta lags the tree it serves by design (the NFS adapter
  journals when a file goes idle), so a check that counts rows straight
  after `std::fs::write` was asserting delivery, which NFS cannot guarantee.
  `conformance::mod` now gives every change assertion a `SETTLE` of ten
  seconds and compares the exact set of paths and kinds, naming what is
  missing and what is unexpected. A lost write still fails the check — at
  the deadline — and now says which path.
- **The writers check is repeated in one job** with other shapes (`8×50`,
  `16×25`, `4×100`, `12×34`, `24×17`): at roughly one failure in five runs,
  a single pass per push was a coin toss. Any round that fails fails the
  test; nothing is retried, and the time budget only cuts rounds short.

## Consequences

- `a_journal_sync_does_not_take_a_write_that_is_landing` (nfs.rs tests, runs
  on every platform) fails on the code before this change with `EBADF` and
  no change row, and passes after.
- `concurrent_writers_hold_over_repetition` runs the writers check five
  times on Linux FUSE and six on macOS NFS, with different thread and file
  counts, inside the existing test binaries and CI jobs. No new job, no new
  required check.
- The adapter no longer journals a file whose write is in flight when a
  `diff` runs; that write is journaled on the next idle period, so a `diff`
  can be one write behind. This matches the FUSE backend, where `diff`
  cannot see a file that is still open either. A caller that must not miss
  a write has to let the writer finish first.
- **Known gap, not fixed here.** Integrate and `graft land` build their
  change set from the delta, after a `sync` IPC. A write still in the NFS
  client's page cache at that moment is in the mount and not in the delta,
  so landing a graft whose last write has not been written back could omit
  that file. Closing it needs the client to flush the mount before landing
  (a `syncfs`-style call, which would need a helper in `graft-fs` because
  `graft-cli` forbids `unsafe`). Recorded as a follow-up rather than folded
  into a flake fix.
- No on-disk format changed.
