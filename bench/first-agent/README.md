# First-agent cost

`measure.sh` is the targeted A/B for what creating and removing a graft costs
in time and memory, next to the create matrix in `bench/`.

```sh
bench/first-agent/measure.sh GRAFT_BINARY WORK_DIR LABEL [RUNS]
```

It prints `label,scenario,metric,value` rows for four fixtures (cold create,
warm create and prune, with the peak RSS and wall time of each) plus one repo
whose single 256 MiB file is modified in Root after the commit, so every
graft has to write it from the object store. `WORK_DIR` must hold the
harness's fixtures (`target/release/graft-bench fixture NAME WORK_DIR/fixtures`).

Two binaries are compared by alternating labels, as in
`bench/results/linux-x86_64-xfs-2026-12-16-firstagent-attribution/`.
