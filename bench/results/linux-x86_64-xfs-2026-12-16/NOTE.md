# How to read this run

Measured on `main` at `3be53fc` (`fix(fs): answer a listing's attributes from
the delta, not its snapshot`, #147), on 2026-12-16, one process at a time on a
docker-hosted 4-vCPU cloud VM with a dedicated 16 GiB XFS loop volume
(`reflink=1`). `graft doctor` reported `xfs` and `reflink supported (FICLONE)`
immediately before the run.

Every file here comes from that one run: `results.csv` and `summary.md` (the
create matrix), `workloads.csv` and `workloads.md` (inside a workspace),
`landing.csv` and `landing.md` (the landing path), and `gate.md`, which is
rendered from the same CSVs. The `graft` and `graftd` binaries were built from
the same commit.

Five CLI-only merges and the 0.4.0 release notes landed after `3be53fc` and
before this directory was published: #148 (ports), #150 (landing report), #146
(root schema), #149 (radar hunks), #152 (ref grafts) and #158 (version bump and
release docs). None of them touches the paths these cells measure — `graft new` and its reflink and layer work, disk and memory
accounting, `materialize`, or the FUSE read and small-write paths — so the
numbers describe current `main`'s behaviour, at the commit named above rather
than at the head that published them. If you need a number from the exact
head, re-run `bench/run.sh` on it.

This run supersedes the earlier `linux-x86_64-xfs-2026-12-16` contents, which
were measured before #139's FUSE write path and before #147; git history holds
them. The FUSE read tax this run records (`ls -R` 1.91× on `medium`, `find`
7.17×, `rg` 4.17×) is what #147 costs, not a regression from it: it made
`readdirplus` answer from the delta instead of an opendir-time snapshot, which
is why a file created and filled in place no longer reports a stale size.
