# Benchmark results

One directory per machine and filesystem (`<os>-<arch>-<fs>`), written by
`bench/run.sh`; the bench workflow's macOS job splits the matrix into
`-small-medium` and `-large`, and workload runs end in `-workloads`. See
[../README.md](../README.md). Each directory with a `NOTE.md` has caveats
worth reading before its numbers.

| Directory | Contents | Source |
| --- | --- | --- |
| `linux-x86_64-xfs-2026-12-15/` | Create matrix on XFS: reflink and FUSE, small/rust/tree-10k/mixed/deep, 1 and 4 agents | Head-to-head baseline (KHA-2) |
| `linux-x86_64-xfs-2026-12-16-large/` | Create matrix on XFS: tree-100k, 1 agent | The published picture, measured on `main` 3be53fc; see its `NOTE.md` |
| `linux-x86_64-xfs-2026-12-15-large/` | Create matrix on XFS: tree-100k, 1 agent | Head-to-head baseline (KHA-2) |
| `linux-x86_64-ext4-2026-12-15/` | Create matrix on ext4: graft's copy fallback and FUSE, 1 and 4 agents | Head-to-head baseline (KHA-2) |
| `linux-x86_64-xfs-2026-12-15-workloads/` | Workloads inside a workspace, reflink and FUSE | Head-to-head baseline (KHA-2) |
| `linux-x86_64-ext4-2026-12-15-workloads/` | Workloads inside a workspace, copy fallback | Head-to-head baseline (KHA-2) |
| `linux-x86_64-xfs-2026-12-15-landing/` | Landing path: materialize --branch --push and integrate | Head-to-head baseline (KHA-2) |
| `linux-x86_64-ext4-2026-12-15-landing/` | Landing path on ext4 | Head-to-head baseline (KHA-2) |
| `linux-x86_64-xfs-2026-12-16/` | The whole suite on XFS, one run: create matrix (small/rust/tree-10k/mixed/deep), in-graft workloads (medium/rust/tree-10k), landing (small/rust/tree-10k) and the gate; `integrate.md` holds the older landing before/after | The published picture, measured on `main` 3be53fc; read its `NOTE.md` |
| `linux-x86_64-ext4-2026-12-16/` | The same suite on ext4, where a graft copies instead of reflinking (no `deep`, as in the 2026-12-15 ext4 run) | The published picture, measured on `main` 3be53fc; read its `NOTE.md` |
| `linux-x86_64-xfs-2026-12-16-before/` | The landing path on `main` e7aadca on the same machine, for the before/after table in the two directories above | integrate optimisation (KHA-5) |
| `linux-x86_64-xfs-2026-12-16-stat-before/` | The landing path on `main` 06addb6 (bay, still `git add -A`) on XFS | staging without the racy rehash (ADR 0064) |
| `linux-x86_64-xfs-2026-12-16-stat-after/` | The same with the stat pass; the interleaved before/after is in its `stat-pass.md` | staging without the racy rehash (ADR 0064) |
| `linux-x86_64-ext4-2026-12-16-before/` | The same on ext4 | integrate optimisation (KHA-5) |
| `linux-x86_64-xfs-2026-12-16-landing-interleaved/` | The landing path on `main` 8a850a9, methods interleaved per round with the order reversed on even rounds, graft against worktree | Landing numbers with the ordering bias removed (GRAF-27) |
| `linux-x86_64-xfs-2026-12-16-fuse-writes/` | The FUSE small-write workload before and after the claims-admission cache, five alternating rounds (ADR 0072) | Closing the `graft-fuse` write tax (GRAF-27) |
| `linux-x86_64-xfs/` | Create matrix, reflink and FUSE | Phase 8 baseline, run 42113580319 |
| `macos-arm64-apfs-small-medium/` | Create matrix, small and medium, reflink and NFS | Phase 8 baseline, run 42113580319 |
| `macos-arm64-apfs-large/` | Create matrix, large (1 and 4 agents), reflink and NFS | Phase 8 baseline, run 42113580319 |
| `linux-x86_64-xfs-workloads/` | In-graft workloads, reflink and FUSE | Phase 8 baseline, run 42113580319 |
| `linux-x86_64-ext4-workloads/` | In-graft workloads, reflink (copy fallback) and FUSE | Phase 8 baseline, run 42113580319 |
| `macos-arm64-apfs-workloads/` | In-graft workloads, reflink and NFS | Phase 8 baseline, run 42113580319 |
| `linux-x86_64-btrfs-netcup/` | Create matrix and in-graft workloads, reflink and FUSE, on btrfs | netcup VPS (4 shared vCPUs), `main` cd964c4; see its NOTE.md |
| `linux-x86_64-ext4-copy-path/` | `graft new` copying without reflinks at 1k–100k files, before and after ADR 0056, plus the same change on XFS reflinks | `bench/copy-path/` |
| `profiles/` | `graft new` step timings against a worktree, and notes | Profile run 42180527426 |
| `nfs-backend/` | NFS against reflink on macOS (small-medium and large) | Phase 7, run 41999454838 |

The matrix and workload jobs ran on different runner machines (the CPU is in
each summary's header), so compare methods within a directory, not across
directories. Earlier results (Phase 4) are in git history at 62afd44.
