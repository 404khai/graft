# What creating and removing a graft costs, before and after #118

Same machine, same 12 GiB XFS loop volume and the same fixtures as the
2026-12-16 baseline. `ab.csv` holds every sample: six interleaved rounds,
each round running the "before" binary (main at `4ef7025`) and then the
"after" binary on a fresh `$GRAFT_HOME`, so drift between rounds hits both
alike. Medians of the six.

`graft new` first agent, then a second graft in the same Root (the "warm"
one, whose layer is cached), then `graft prune --wait`:

| fixture | step | before | after | change | before | after | change |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| small (Node, 1k files) | cold create | 445 ms | 430 ms | −3% | 103.1 MB | 103.5 MB | 0% |
| small (Node, 1k files) | warm create | 40 ms | 35 ms | −12% | 14.7 MB | 14.5 MB | −1% |
| small (Node, 1k files) | prune | 45 ms | 40 ms | −11% | 12.7 MB | 12.3 MB | −3% |
| medium (Node, 30k files) | cold create | 2 070 ms | 1 980 ms | −4% | 202.1 MB | 201.8 MB | 0% |
| medium (Node, 30k files) | warm create | 650 ms | 665 ms | +2% | 31.8 MB | 24.6 MB | −23% |
| medium (Node, 30k files) | prune | 1 210 ms | 1 165 ms | −4% | 12.8 MB | 12.7 MB | −1% |
| tree-10k | cold create | 250 ms | 240 ms | −4% | 22.6 MB | 18.7 MB | −17% |
| tree-10k | warm create | 235 ms | 250 ms | +6% | 22.7 MB | 19.0 MB | −16% |
| tree-10k | prune | 385 ms | 390 ms | +1% | 12.7 MB | 12.8 MB | +1% |
| tree-100k | cold create | 1 960 ms | 2 055 ms | +5% | 102.3 MB | 65.9 MB | −36% |
| tree-100k | warm create | 1 975 ms | 1 965 ms | −1% | 102.2 MB | 65.9 MB | −36% |
| tree-100k | prune | 3 760 ms | 3 740 ms | −1% | 12.8 MB | 12.9 MB | 0% |

Time changes of ±5% at these sizes are inside this VM's run-to-run spread;
the memory changes are not (the before and after samples do not overlap).

## The fair comparison: until the tests can run

`runnable.csv`, five alternating rounds on the same volume. `graft new` builds
the layer; the worktree side is `git worktree add --detach` followed by the
`npm ci --offline --no-audit --no-fund --ignore-scripts` its tests need (the
same command the fixture's `graft.toml` declares as its layer build, and the
same one the create matrix runs for a worktree before its ready step). Both
workspaces then run `npm test` successfully.

| fixture | `graft new` (layer included) | `git worktree add` + `npm ci` |
| --- | ---: | ---: |
| small (1k files) | 0.50 s, 102.7 MB | 0.46 s, 91.4 MB |
| medium (30k files) | 2.20 s, 199.6 MB | 2.31 s, 188.9 MB |

The baseline's 3.8x on create and 19x on create RSS compare an end state with
a step. Against a worktree that has done its install, graft is at parity in
time and 1.1x in memory; the difference is graft's client (15 MB against
`git worktree add`'s 5.5 MB), with `npm ci`'s 93 MB on both sides.

## Where the first agent's memory and time go

`small`, cold create, before: **103 MB** peak, and 93 MB of it is not graft.
`npm ci` alone peaks at 93 MB in 0.30 s, and `graft new` runs the layer build
in-band, so GNU `time`'s `%M` - the peak of the whole process tree - reports
it. Graft's own peak on that same creation is 15 MB, against `git worktree
add`'s 5.5 MB. The 0.44 s decomposes as 0.04 s checkout, 0.30 s `npm ci`,
0.05 s linking the built layer back into the graft and 0.05 s of graft's own
work. Deferring the install (see ADR 0065) is the only way to remove it, and
it is the owner's call, not this change's.

## Peak memory follows the tree's index, not the bookkeeping

`tree-100k` creation peaked at 102 MB, of which 88 MB was heap: 17 MB for the
base tree's index, 22 MB for Root's index plus a `HashMap` of it, 22 MB for a
`BString` and a `PathBuf` per file, 20 MB for two stats vectors, 18 MB for the
index serialised to memory and decoded again. Only the first is git's own
format; the rest is bookkeeping. After the change the peak is 66 MB, and what
remains is one entry per file for the base tree, one for Root's index and one
for git's cache tree (`TREE`, ADR 0012), which `git status` in a graft
depends on.

## One 256 MiB file written from an object

Root's copy of a 256 MiB file is modified after the commit, so the graft must
write it from the object store through the filter pipeline. Before the change
the file was held three times (the blob, the filtered copy, the write buffer);
now once:

| | before | after |
| --- | ---: | ---: |
| peak RSS of `graft new` | 799.5 MB | 275.5 MB |
| wall time | 0.55 s | 0.26 s |

What remains is the object itself: gix hands a blob back whole, so one copy is
the object's size. Streaming the decompression as well is a separate change;
the two copies this change removed were the ones graft made itself.

## Prune

Prune is 12-13 MB on every fixture, from 1 000 to 100 000 files, before and
after: it does not scale with the tree. Traced, it is 5.1 MB of resident code
for a 25 MB binary, 6.2 MB to open Root (gitoxide and SQLite pages; peak heap
across the whole command is 0.4 MB) and 1.3 MB for the lost-work check.
`git worktree remove` is 4.6 MB because it is a small C program opening one
repository. Prune's time is already a win against worktrees (45 ms against
82 ms on `small`, 390 ms against 500 ms on `tree-10k`).

## Reproduce

```sh
scripts/mount-test-filesystems.sh /tmp/fs $(id -u):$(id -g)   # sudo; XFS + ext4 + btrfs
target/release/graft-bench fixture small /tmp/fs/mnt/xfs/fixtures
bench/first-agent/measure.sh target/release/graft /tmp/fs/mnt/xfs after 6
```

The create matrix for both binaries is in
`bench/results/linux-x86_64-{xfs,ext4}-2026-12-16-firstagent-{before,after}/`
(`bench/run.sh --suite matrix --fixtures small,tree-10k --agents 1,4
--methods graft,worktree --runs 3 --no-gate`, the before one run from a
worktree of `main` so each binary came from its own tree).
