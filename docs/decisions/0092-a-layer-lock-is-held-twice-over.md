# 0092: A layer lock is held by an OS lock and by this process

Status: accepted

## Context

Builders and `graft gc` claim a layer key with an exclusive `flock` on
`layers/<layer-key>.lock` (`LayerCache::lock` / `try_lock`, ADR 0004).
That is the right primitive for excluding another process: on Linux and
macOS it is `flock(2)`, taken per open file description, so a second
`open` of the same path in the same process is refused as well. Both
facts are established — `File::try_lock`'s documented platform behaviour,
XNU's `sys_flock` keying the lock on `fp->fp_glob`, and a local probe
that took 60,000 same-process second locks on macOS without one being
granted.

Two things the file lock alone does not buy.

**Filesystems that emulate `flock`.** On NFS and SMB the kernel emulates
`flock` with POSIX record locks, which are owned by the *process*, not by
the open file description. A second `try_lock` in the same process then
succeeds, and two builders in one graftd, or two threads preparing the
same dependency layer, both build and install it. `$GRAFT_HOME` is a
plain data directory (AGENTS.md §5) and home directories on NFS are
ordinary, so this is reachable on the first-class platforms.

**A lock for the wrong key.** `install` and `remove` take a
`&LayerLock` and used to ignore which key it covered, so a guard for key
A authorised installing key B.

## Options considered

1. **Keep `flock` alone.** Correct on local APFS, btrfs, XFS and ext4;
   silently not exclusive in one process on NFS and SMB.
2. **Switch to `fcntl` record locks.** They are process-scoped, so they
   do not exclude a second lock in one process either, and they carry a
   worse footgun: closing *any* descriptor for the file releases every
   lock the process holds on it — which `try_lock` does on every call
   while holding a different descriptor for the same file.
3. **Keep `flock` and add a registry of the keys this process holds,**
   keyed by the canonical cache directory, with a condition variable so
   `lock` waits and `try_lock` refuses exactly as the cross-process case
   does. Carrying the key in the guard lets `install` and `remove` check
   it.

## Decision

Option 3. The OS lock stays the cross-process exclusion; the registry is
the in-process one, consulted before the syscall. A guard releases both,
closing the file before signalling waiters so a woken waiter does not
block on a lock this process still holds.

`remove` now also refuses an entry whose key its guard does not cover.

## Consequences

- A same-process second acquisition is refused on every filesystem,
  before any syscall, so it is also cheap.
- The registry is process-global state keyed by canonical path. Two
  `LayerCache` values for one directory share it; a cache directory
  reached by two different paths is one directory (canonicalised) and
  shares it too.
- A forked child inherits the lock's descriptor and keeps the OS lock
  until it `exec`s, so an unrelated `fork` in the same process can make
  `try_lock` report "held" for a moment after the guard is dropped. That
  is the correct reading of the OS lock (something does hold it) and
  callers already treat `None` as "wait"; tests that assert a key is free
  immediately after a drop poll for it instead
  (`layer::tests::take_when_free`).
