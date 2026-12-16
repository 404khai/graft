# How to read this run

The `tree-100k` create matrix on `main` at `3be53fc`, measured on 2026-12-16 on
the same machine and XFS loop volume as `linux-x86_64-xfs-2026-12-16`, one
workspace method at a time, 2 runs per cell, 1 agent.

It is published separately because a 100k-file fixture takes about ten minutes
per pass and would otherwise gate every merge. Read its ratio against
`worktree` within this directory; do not mix its absolute values with the
smaller fixtures, which were measured in a different pass.

The CLI-only merges that landed after `3be53fc` (#148, #150, #146, #149, #152,
#158) do not touch the create, disk or prune paths measured here.
