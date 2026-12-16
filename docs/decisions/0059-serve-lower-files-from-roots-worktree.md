# 0059: Serve untouched lower files from Root's working tree

Status: accepted

## Context
On a filesystem without reflinks a graft costs a full copy of the tree, the
same disk a `git worktree` costs (ADR 0056), so the one thing Graft cannot be
on ext4 — cheap — is what makes it worth having. The virtual (FUSE) backend
costs nothing per create, but its read path was 5–50× slower than a copy on the
medium fixture on ext4, which no amount of disk saving pays for.

Measured on 2026-12-16 (4 vCPU cloud VM, ext4 loop volume, medium fixture:
20 000 tracked modules of ~5 KiB, 10 000 `node_modules` files, kernel 6.1.158,
no `FUSE_PASSTHROUGH`, which needs 6.9):

| workload | copy graft | worktree | lazy graft, before |
| --- | ---: | ---: | ---: |
| `rg` over the tree | 60 ms | 55 ms | 1 140 ms |
| `ls -lR` | 180 ms | 177 ms | 1 330 ms |
| `find -type f` | 20 ms | 20 ms | 165 ms |
| cold build | 812 ms | 937 ms | 3 860 ms |
| 10 000 × 1 KiB writes | 240 ms | 230 ms | 12 020 ms |

Instrumenting the daemon (`graft stats`, `strace`, `/proc/<pid>/stat`) split the
`rg` loss into three parts, in order of size:

- **Decompressing a git blob on every first read.** `open` averaged 102 µs and
  took 2.0 s of daemon CPU for 20 000 files: gix inflated each zlib blob and
  copied it into a 64 MiB cache that a 98 MB tree thrashes.
- **A round trip per attribute.** `ls -l` also asks `listxattr` for every file
  (ACLs, security context); answering "no xattrs" cost one FUSE request and
  reply per file, 30 269 of them.
- **Two requests per entry for directories.** Plain `readdir` makes the kernel
  `lookup` each entry to learn its type and attributes; `readdirplus` answers
  both in one reply, but it also makes the kernel instantiate an inode per
  entry, which it later `forget`s.

The write path lost for its own reasons: `std::fs::write` produced four SQLite
transactions per file (stage, the kernel's `setattr` of the modification time,
the journal, and the staging cleanup) plus two blob stores of the same bytes.

## Options considered
1. **`FUSE_PASSTHROUGH`** (Linux 6.9+), where the kernel hands `read`/`write`
   straight to a backing file opened by the daemon. Best possible read path,
   but it does not exist on 6.1 — the kernel of most Linux cloud images today —
   so it cannot be the answer for the default backend. It remains work for a
   later phase, behind a capability probe.
2. **An unpacked-object cache** per Root (decompressed blobs on disk). Fixes
   inflation, costs a second copy of every read file on disk and needs its own
   garbage collection; the disk cost is the very thing being fixed.
3. **Read through Root's working tree** when its file is proven to hold the
   base commit's bytes. No decompression, no extra disk, and the pages Root
   already has cached are the pages the graft reads. Needs a proof per file.
4. **Trust Root's index** (`stat` matches, entry unchanged since checkout) as
   git itself does. Cheapest, but it makes correctness depend on a second
   on-disk structure that a `git update-index --assume-unchanged` or a stale
   index would silently undermine.
5. **Hardlinks or overlayfs.** Already rejected with measurements in ADR 0056:
   a write inside the graft would change Root's file, or needs `CAP_SYS_ADMIN`.

## Decision
Option 3, with option 1 as future work.

**A lower file is served from Root's working tree only once that file has been
hashed to the base tree's own blob id.** The proof is the object id, not a
timestamp: `graft-fs` hashes the file (git's `blob <len>\0` framing, the
repository's hash kind) and compares it with the tree entry's id. The answer is
remembered against the file's `dev`, `ino`, `size`, `mtime` and `ctime`, so a
file that has not been touched since it was verified is not hashed again, and a
file that has been touched is re-verified before it is trusted. A file whose
bytes go through git attributes is never used (what is on disk is not what the
blob holds). Anything that fails the proof — a dirty Root, a graft created from
an older ref, a filtered path — falls back to the object store with no error
and no warning.

The rest of the read path was fixed with kernel caching, none of which needs
6.9:

- `readdirplus`, so one reply carries a name, its inode and its attributes.
  Attributes are computed per entry *on demand* and cached in the directory
  handle, so a walk that only wants names (`find`) pays nothing for them.
  `FUSE_READDIRPLUS_AUTO` lets the kernel ask for names alone when nothing
  needs `stat`: `find -type f` over the medium fixture then takes 100 ms
  instead of 213 ms, while `ls -lR` (which wants attributes) goes from 278 ms
  to 430 ms, because the kernel mixes plain `readdir` with `readdirplus`. The
  walk is the workload agents run over whole trees, so the adaptive form is
  the one shipped.
- `listxattr`/`getxattr` answer `ENOTSUP`. A graft carries no extended
  attributes — git does not store them — and saying so once stops the kernel
  asking about every file.
- `FUSE_ATOMIC_O_TRUNC`, `FUSE_PARALLEL_DIROPS`, `FUSE_CACHE_SYMLINKS`,
  `FUSE_ASYNC_DIO`, `clone_fd`, one worker thread per core, a 1 MiB maximum
  write and 64 requests of background depth.
- The entry/attribute TTL stays 60 s: every change to a graft arrives through
  its own mount, so the kernel's caches cannot be stale relative to it.

The write path got two changes that survived measurement:

- `FUSE_ATOMIC_O_TRUNC`, so an `O_TRUNC` open arrives as the open it is
  instead of a separate `setattr`.
- A 1 MiB maximum write, so a large sequential write costs 1 024 requests
  per GiB instead of 8 192.

One more was taken out for a reason that is not yet understood: counting the
`getxattr`/`listxattr` requests in the shared operation table (the table
`graft stats` reads) made `conformance::concurrent_writers` return zeroed file
contents about three runs in five, with every other change in this branch
disabled. Removing the two counters and keeping the `ENOTSUP` answers makes the
suite pass on repeated runs. Two atomic increments should not be able to do
that, so the mechanism is unexplained rather than fixed; the counters bought
nothing, so they are gone. **ADR 0060 found the cause**: it was the
`FUSE_WRITEBACK_CACHE` this branch enabled, not the counters — a journal copy
could be taken before a write the kernel had not yet delivered. The counters
only shifted the timing, and five runs per configuration cannot tell a 20 %
failure rate from zero.

Two others were measured and taken out again, because they put a guarantee at
risk for a gain the benchmark could not see:

- Skipping the journaled modification time when a dirty staging file is
  already pending. It lets a file that is rewritten concurrently stop being
  journaled at all: the NFS server keeps one write handle per inode, so a
  second open of the same file replaces the first without releasing it, and
  the file is only journaled when its handle goes idle. With the eager
  journaling removed, that never happened for one file in
  `conformance::concurrent_writers`. Reported separately: `NfsFs::writer`
  leaks a handle when an inode is opened twice.
- Hashing a blob before copying it, to skip storing bytes that are already
  stored. The hash and the copy are two reads of the same file, so a file
  being written at that moment can be stored under the hash of its earlier
  contents.

## Consequences
- A graft's bytes and `stat` answer for the base commit, never for Root's
  working tree: `serves_the_base_commit_not_a_changed_root_file`
  (`crates/graft-fs/tests/view.rs`) changes Root's file under a live view, in
  size and at the same size, and asserts both the bytes and the size stay the
  base commit's. `serves_exactly_what_a_checkout_has` compares the whole view
  against a checkout, which also covers the CRLF/filtered paths that are never
  backed.
- The first read of a file pays one hash of its bytes (about 3 µs for 5 KiB)
  instead of one inflate. Serving files from the object store is still the
  fallback for every file the proof rejects.
- Modification times inside a graft are journalled to the millisecond of the
  write, not to the nanosecond the kernel stamped. Nothing reads a graft's
  contents or delta by time.
- `GRAFT_FS_BACKING=off` turns the working-tree read path off for debugging.
  No on-disk structure changed.
- `FUSE_PASSTHROUGH` remains the way to remove the per-request cost entirely;
  it is worth a phase once 6.9 is common, and the daemon already logs the
  negotiated capabilities.
- This does not make the lazy backend the default on a filesystem without
  reflinks. It closes most of the read gap and none of the metadata gap: a
  copy is still 5–6× faster at `rg`, `ls -R` and `find`, and 45× faster at
  10 000 small writes, because each of those writes is still two SQLite
  transactions and two FUSE requests. Choosing between the two is a per-Root
  decision (`graft new --backend fuse` where disk binds, the copy where
  latency does), and turning lazy on by default belongs to a later
  default-backend decision once small writes are cheap.
