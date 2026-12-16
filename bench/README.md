# Benchmarks

`graft-bench` measures Graft against the three ways a person gives agents a
workspace today: `git worktree add`, a local `git clone` (objects hardlinked)
and `git clone --shared` (no objects copied at all). It has four suites:

`--fixtures` selects the create matrix's fixtures; `--workload-fixtures` and
`--landing-fixtures` select each other suite's (the workloads default to
`medium`, the landing suite to `small,rust,tree-10k`).

| Suite | Question it answers | Files |
| --- | --- | --- |
| **matrix** | How long until N agents can start, at what disk, inode and memory cost, and how long to remove the workspaces? | `results.csv`, `summary.md` |
| **workloads** | What does an agent spend inside the workspace: build, test, git, search, walk, writes, and graft's own status/diff/radar/ls? | `workloads.csv`, `workloads.md` |
| **landing** | How does the change get into history: `materialize --branch --push` and `integrate` against commit+push and `merge --no-ff`? | `landing.csv`, `landing.md` |
| **gate** | Where does a graft method lose to worktrees? Fails when any graft value loses. | `gate.md` |

`bench/run.sh` runs all of them and writes `bench/results/<label>/`, including
a dated `<date>-<label>.md` and `<date>-<label>.json` with every row.

## Run

```sh
bench/run.sh                                    # matrix, workloads, landing, gate; 3 runs
bench/run.sh --suite matrix --fixtures tree-10k --agents 1,4 --runs 3
bench/run.sh --suite landing --fixtures rust,small --runs 3
bench/run.sh --suite workloads --workload-fixtures rust --runs 1 --samples 3 --backends reflink,fuse
```

`run.sh` builds `graft` and `graft-bench` in release mode and measures on a
dedicated volume:

- **macOS**: creates a sparse APFS disk image (no sudo), capped at the host's
  free space minus 4 GiB, with Spotlight indexing off, and removes it
  afterwards. `--image-size GIB` sets the cap.
- **Linux**: pass `--work DIR` on a dedicated filesystem. CI and the baseline
  results use loop-mounted XFS (reflinks) and ext4 (no reflinks, so grafts
  copy); `scripts/mount-test-filesystems.sh` makes them.

It needs `git`, `node` and `npm`, `cargo` for the Rust fixture, `rg` for the
search workload, and `/usr/bin/time` for peak RSS. Nothing touches the
network: the Node fixture vendors its dependencies, the Rust one has none.

## Fixtures

All fixtures are generated deterministically from a blake3 stream keyed by
path, so the bytes are identical on every machine and every run; a marker
file caches them under the work directory.

| Name | Kind | Tracked files | What it is for |
| --- | --- | --- | --- |
| `small` | Node | ≈1k | The smallest realistic project; overhead dominates. |
| `medium` | Node | ≈20k | A mid-size app with a 10k-file `node_modules`. |
| `large` | Node | ≈200k | The large-repo case (needs ~12 GiB for 4 worktrees). |
| `rust` | Rust | ≈250 | A real `cargo build`/`cargo test`: 24 crates and an app. |
| `tree-1k` | Tree | ≈1k | Plain files: the cost is the tree itself. |
| `tree-10k` | Tree | ≈10k | The same, at the size most repos reach. |
| `tree-100k` | Tree | ≈100k | Where O(files) creation shows. |
| `mixed` | Tree | ≈10k | 10k files plus 8 assets of 8 MiB: reflink and copy diverge. |
| `deep` | Tree | ≈10k | Every file 40 directories deep: path-walk cost. |

Node fixtures have `npm test` and an incremental `npm run build`; Rust has
`cargo test`; plain trees have no build (`true`), so "ready" is create alone.

## What is measured, and how

Every cell (fixture × method × agents) is repeated at least five timed
creations (`MIN_SAMPLES`); a cell with N agents is repeated `ceil(5/N)` times,
all workspaces pruned and the method reset in between.

| Metric | Definition |
| --- | --- |
| create | time of the workspace command alone (`graft new`, `git worktree add`, `git clone`). Median over all timed creations in a run; **p95** over the same samples. |
| ready | create + whatever makes the workspace usable (Node: `npm ci` where the method needs one; all: a passing test). Reported for the first agent and for later agents separately, since the first may build a shared layer. |
| disk added | drop in free space on the dedicated volume with all N workspaces present, Graft's `$GRAFT_HOME` (blobs, layers, index) included. |
| inodes added | `df -P -i` used-inode delta on the volume; blank on btrfs and APFS, which report placeholder counts. |
| entries added | files + directories + symlinks in the workspaces and in the method's own state, counted by walking them (real on every filesystem). |
| rss: create / prune | peak RSS of the workspace command, from `/usr/bin/time` (`%M`), measured on one extra creation outside the timed samples. It is the client process: for the virtual backends the data lives in `graftd`, whose RSS is reported by `graft stats`, not here. |
| prune | time to remove one workspace (`graft prune --wait`, `git worktree remove`, `rm -rf`). |

Values are medians over runs, ± the spread `(max − min) / median`. A single
run's spread is its sample range instead. Values below the noise floor
(100 ms, 1 MiB) are shown but not held to the ±10% reproducibility criterion,
marked "below floor". Peak RSS has no per-run spread: it is one sample per
run, and its median is reported.

### Caches and machine state

- Page cache, npm cache and each fixture's git index are **warm**: one
  discarded single-agent cell per fixture and method runs first, so the
  machine's first touch of a fixture is not measured. `--no-warmup` disables
  it. Caches are never dropped between runs: results compare methods on the
  same machine in the same state, not absolute cold-start numbers.
- Graft's layer cache starts **cold** for every cell (`$GRAFT_HOME` is per
  cell), so the first agent pays for a build and later ones reuse it; that is
  the behaviour being measured.
- The load average at the start is recorded in every header. Run nothing else
  on the machine during a measurement.

### Workloads

Each method gets one ready workspace per run (setup untimed), then each
workload runs one discarded warm-up and `--samples` timed repetitions. The
workload set follows the fixture kind: Node gets `build-cold`, `rebuild`,
`test`; Rust gets `cargo-build-cold` and `cargo-test`; both and plain trees
get `git-status`, `git-diff`, `git-commit`, `rg`, `find`, `ls -R`,
`write-10k-small` and `write-1gib`. Graft methods additionally run
`graft-status`, `graft-diff`, `graft-radar` and `graft-ls`; other methods
record them as n/a rather than inventing a comparison.

### Landing

Each method gets a fresh clone of the fixture as Root and a fresh bare
`origin`, applies the same change (one edited file plus one new file), then:

- **land-branch-push**: `graft materialize --branch --push` against
  `git add` + `git commit` + `git push`;
- **merge-to-main**: `graft integrate` against `git merge --no-ff` followed
  by the same test gate, so both sides do the same work.

Each method's pushed branch and merged `main` are compared by **tree hash**:
the same change must produce the same content whichever workspace it came
from, and a disagreement is reported in `landing.md` instead of hidden.

### The gate

`graft-bench gate <dir> --default graft` compares every graft value with the
worktree baseline: **beats** when lower by more than either run's spread,
**ties** within it, **loses** otherwise. It exits non-zero if the default
method does not beat the baseline on create, ready, disk or prune, or any
graft method loses on any value. It runs after the upload in CI so the numbers
are kept either way, and never gates merges (AGENTS.md §6).

## Reproducing on another machine

Linux with XFS (reflinks) and ext4 (copy fallback):

```sh
sudo apt-get install -y xfsprogs btrfs-progs fuse3 ripgrep
sudo env SIZE=12G scripts/mount-test-filesystems.sh /mnt/graft-bench "$(id -u):$(id -g)"
bench/run.sh --suite matrix --work /mnt/graft-bench/mnt/xfs --label linux-x86_64-xfs \
  --fixtures small,rust,tree-10k,mixed,deep,tree-100k --agents 1,4 --runs 3 --no-gate
```

macOS on APFS (reflinks) needs no sudo:

```sh
bench/run.sh --suite matrix --label macos-arm64-apfs \
  --fixtures small,rust,tree-10k,mixed,deep --agents 1,4 --runs 3 --no-gate
```

`run.sh` reports the filesystem and whether it supports reflinks in the
header of every result, so a result is never read without knowing the medium
it was measured on. On APFS `df -i` reports placeholders: inode columns read
"n/a" and the entry counts carry the same information.

## Results

`bench/results/` holds one directory per machine and filesystem, plus one
dated Markdown + JSON pair per run. See
[`bench/results/README.md`](results/README.md).

## What still loses to a worktree

From `gate.md` for `linux-x86_64-xfs-2026-12-16`, measured on `main` at
`3be53fc`: a full pass, matrix and workloads and landing in one run, read
against each cell's own spread.

**The default backend (`graft`, reflinks) loses twelve cells, and all twelve
are 6-70 ms commands whose difference is 1-20 ms.** `git-commit` inside a graft
is the one with a direction that repeats across runs: 68 against 50 ms on
`medium` (1.34×), 26 against 20 ms on `rust`, 63 against 46 ms on `tree-10k`.
Git's own binary on the same tree writes the objects into the graft's private
`.git`, and 15-20 ms is what that costs. The rest sit inside a spread: `git-status` 41 against 41 ms on
`tree-10k` (the worktree at ±146%), `find` 6 against 6 ms (±52% against ±56%), `ls -R` 70 against 67 ms and 13 against 12 ms,
`rg` 8 against 7 ms, `git-diff` 38 against 27 ms on `tree-10k` (±25% against
±16%). At these sizes the timing is process start and page cache, not work.

Where it wins with room to spare: `create` 0.34-0.38× on `tree-10k`, `mixed`
and `deep` (262 against 764 ms, 266 against 814 ms, 327 against 860 ms at four
agents), `disk added` 0.04-0.09× per agent (6.0 MiB against 84.9 MiB on
`tree-10k`), `ready, later agents` 0.34× on the tree fixtures, `prune` on every
tree fixture, and `write-1gib` level with a worktree (1.38 against 1.48 s).
On `tree-100k`, `linux-x86_64-xfs-2026-12-16-large`: create 2.37 s against
7.36 s and 61.6 MiB against 850.7 MiB per agent.

Two exceptions are worth stating plainly rather than burying:

- **`graft-fuse`, the opt-in backend, is slower on everything that is not
  creation.** `ready, first agent` on `rust` 3.33 s against 1.83 s (1.82×, a
  full `cargo build` through the mount), `cargo-build-cold` 2.18×, `find` 7.17×
  on `medium` and 3.70× on `tree-10k`, `rg` 4.17×, `ls -R` 1.91×, and
  `write-10k-small` 17.9-21.8× (4.77-5.80 s against 266 ms). The write figure
  was 11.08 s before the claims-admission cache (#139); what is left is the
  per-file transaction. That is the price of creating a workspace in 45 ms and
  64 KiB, and it belongs to whoever uses it knowingly.
- **`merge-to-main` is not like-for-like.** `graft integrate` is a queue, a
  history replay, a test gate and an incremental landing; the baseline is one
  `git merge --no-ff` plus the same test gate. On `tree-10k` that is 1.12 s
  against 266 ms, on `rust` 2.20 s against 1.97 s, and the comparison should
  not be read as parity. `land-branch-push` is graft's to lose and it does not:
  100 against 183 ms, 89 against 98 ms, 193 against 493 ms.

Five CLI-only merges (#148, #150, #146, #149, #152) landed after `3be53fc`
but before this run was published; none touches the create, disk, memory,
materialize or FUSE read and write paths measured here, and the results
directory's `NOTE.md` says so where the number lives.
