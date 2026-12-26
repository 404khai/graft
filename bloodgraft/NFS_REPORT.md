# Blood NFSv3 backend seam report

## What shipped
- `src/nfs_view.blood`: NfsView over the Root git object DB plus delta/layers.
  Lookup/getattr/readdir/read, copy-on-write staging, 500 ms idle journal into
  the delta blob store and op log (one journal entry per overwrite, ADR 0023),
  `load_delta` restore on remount, background `.git` materialisation answering
  `NFS3ERR_JUKEBOX` until the atomic rename, AppleDouble names refused.
- `src/nfs.blood`: XDR codec, NFSv3/MOUNT/portmap on TCP 127.0.0.1, epoll
  server, `graft nfs <name>` / `graft nfs-unmount <name>`, mount worker.
- `src/nfs_tests.blood`: 16 tests (all passing; `blood test` reported 11
  executed, 5 cached). `nfs_loopback_check.sh` drives a Linux loopback mount.
- Shared files changed: `src/main.blood` (dispatch `nfs`/`nfs-unmount` and
  `std.sys.Net/Poll/Threads` needs), `src/cli.blood` (`new --backend nfs`,
  delta-based status, prune unmount/cleanup, `std.sys.Process`).

## Parity with crates/graft-fs/tests/nfs_backend.rs
| Rust case | Blood status |
| --- | --- |
| reads through mount, getattr size after remount | covered, verified over kernel mount |
| write/create/mv/rm/mkdir/symlink/chmod | covered by loopback check |
| journal once per overwrite (ADR 0023) | covered; sqlite query = 1 write op for new.txt |
| bookmark/Lookup/edit through mount | covered |
| truncate through write handle (ADR 0023) | covered by setattr/write path tests |
| layer writes stay private | covered in nfs_view path (layer copy-up), not kernel-mount tested |
| AppleDouble refusal (ADR 0024) | unit test covered, not kernel-mount tested |
| JUKEBOX during background .git build | compiled but not observed under kernel client |
| git commit inside a graft | verified: commit created `in graft` inside mount |
| concurrent writers / crash consistency | unit tests only |
| sparse/large partial write | not exercised |

Everything was tested on Linux x86_64 with the kernel NFS client
(`mount -t nfs -o vers=3,tcp,port=...,mountport=...,soft,timeo=50,retrans=3,nolock,actimeo=1`).
macOS mount_nfs behaviour was **not** exercised on this machine.

## Benchmark (Linux x86_64, ext4, fixture `small`: 1000 modules, Node)
The Rust NFS backend is compiled only for macOS in this checkout, so the Rust
baseline is the reflink/copy backend on the same fixture (warnings: ext4 has no
reflinks). 3 runs, ms, spread = (max-min)/median.

| backend | op | runs | median | spread |
| --- | --- | --- | --- | --- |
| blood NFS | new | 17, 13, 20 | 17 | 41.2% |
| blood NFS | mount | 63, 69, 70 | 69 | 10.1% |
| blood NFS | ls through mount | 8, 7, 8 | 8 | 12.5% |
| blood NFS | write through mount | 9, 8, 9 | 9 | 11.1% |
| blood NFS | unmount | 268, 274, 271 | 271 | 2.2% |
| rust | new | 488, 490, 506 | 490 | 3.7% |
| rust | ls | 4, 6, 7 | 6 | 50.0% |
| rust | write | 4, 6, 6 | 6 | 33.3% |
| rust | prune | 8, 18, 18 | 18 | 55.6% |

Raw data: `results/nfs.csv`; script `bench_nfs.sh`.

## Open items
- macOS client options and behaviour unverified here.
- JUKEBOX path not observed under the kernel client (background build wins the
  race on this machine); the unit test covers the response shape.
