# 0072: A virtual graft's write reads a cached claim view, not the store

Status: accepted

## Context

Every journaled write in a virtual graft is admitted against other live grafts'
claims before it lands (`ClaimsAdmission`, ADR 0018). That check opened a
`Store` — a SQLite connection, with the work opening one does — and ran two
queries per written file: `live_claims(path)` and `graft_by_id`. A workload that
writes 10 000 small files therefore opened the store 10 000 times.

Measured on tree-10k, XFS, with `graft stats` and temporary probes: writing
10 000 × 1 KiB through a FUSE graft took 12.4 s, of which the op log was 3.3 s
and the blob store 0.34 s; `flush` averaged 662 µs per file and `create`
288 µs, against 10 µs for the write itself. Opening the store and querying it
per file is where most of the remainder went.

## Options considered

1. Leave it. Admission is correctness-adjacent, so it was never measured.
2. Cache the claim view for a short window of writes and keep one connection.
   Claims are soft (ADR 0018): a stale view admits a write that a claim
   registered microseconds earlier would have questioned, which is the failure
   the radar is already allowed to have.
3. Batch the op log instead. Rejected: the journal is 27% of the cost, and a
   batched commit would break "a crash loses at most the in-flight operation".

## Decision

Option 2. `ClaimsAdmission` keeps one `Store` open for the process and reads
`live_claims(None)` into a cache that is refreshed at most once every 512
admitted writes; the per-path question is answered in memory from that view.
`graft_by_id` still goes to the store, since it answers about the graft rather
than about claims and runs once per write.

## Consequences

- The FUSE small-write workload drops from a 16.75 s median to 5.46 s over five
  alternating rounds (three times faster), with no overlap between the sets.
- The op log, blob store and every durability guarantee are untouched: a write
  still commits its own journal row before it is acknowledged, and `kill -9`
  still loses at most the operation in flight.
- An admission decision can be up to 512 writes stale. Claims are advisory and
  the radar reports overlaps from its own index, so the worst case is admitting
  a write that would have been questioned — never losing one.
