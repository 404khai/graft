# How to read this run

Measured on `main` at `3be53fc` on 2026-12-16, on a dedicated 16 GiB ext4 loop
volume where reflinks are unavailable, so `graft new` copies files instead
(`graft doctor` reported `ext4` and `reflink not supported`). Same machine,
image size and protocol as the XFS run of the same date; only the filesystem
differs.

`graft` here is the copy fallback: its `create` is still below a worktree's
because it copies one working tree instead of checking out every file from
git, but its `disk added` matches the worktree's — the sharing that makes the
XFS numbers what they are is absent, and this directory is the honest measure
of what Graft costs on a filesystem without copy-on-write.

CLI-only merges (#148, #150, #146, #149, #152, #158) landed after the measured
commit; none touches the create, copy, disk or prune paths measured here.
