# Graft

Copy-on-write workspaces for parallel coding agents: a permanent replacement
for `git worktree`.

Every agent gets a **graft**: a copy-on-write view of one shared **Root** plus
a private delta that holds only what that agent changed. Creating, forking and
pruning a graft is meant to take about a second regardless of repo size. On
top of that, Graft gives each graft its own runtime (ports, databases, `.env`),
detects overlapping edits between agents while they work, and lands finished
work into Root through a tested merge queue. The output is always ordinary git
history.

> **Status:** 0.5.0. Every phase of the plan is built and tested. This release
> gives an orchestrating agent a loop over MCP — `graft_ref`, `graft_compare`,
> `graft_land`, `graft_materialize` and `graft_ports` — and makes every refusal
> say which state it is in and one next step. `graft radar` warns when another
> Root of the repository was not searched, `graft prune --dry-run` decides
> without deleting, `graft doctor` accounts for space and what pruning frees,
> and `graft ls` names a graft's landing branch, last use and saving. Init
> writes a starter `graft.toml`, `graft new` announces a copy before it
> starts, and claims on a directory cover the files created under it (schema
> v14, format 26). The performance work (beating worktrees on every workload)
> is still in progress, and the measured results below show where grafts still
> lose. See
> [docs/architecture.md](docs/architecture.md) for the design.

## Install

- **Prebuilt** (Linux x86_64 and aarch64 with glibc 2.34+, macOS arm64).
  Homebrew is one way to install Graft, not the way: on Linux this one
  line is the whole install, with no package manager and no tap.

  ```sh
  curl -fsSL https://raw.githubusercontent.com/404khai/graft/main/scripts/install.sh | sh
  ```

  It picks the archive for your platform, installs the latest release's
  `graft` and `graftd` into `~/.local/bin` after checking the archive's
  SHA-256 ([script](scripts/install.sh); set `GRAFT_INSTALL_DIR` for another
  directory, or pass a version: `sh -s -- 0.5.0`). There are three release
  archives, one per supported platform:
  `graft-<version>-x86_64-unknown-linux-gnu.tar.gz`,
  `graft-<version>-aarch64-unknown-linux-gnu.tar.gz` and
  `graft-<version>-aarch64-apple-darwin.tar.gz`, each with a `.sha256`
  beside it. To install by hand instead, note that each archive holds a
  `graft-<version>-<target>/` directory:

  ```sh
  v=0.5.0 t=x86_64-unknown-linux-gnu   # or aarch64-unknown-linux-gnu, aarch64-apple-darwin
  curl -fsSLO "https://github.com/404khai/graft/releases/download/v$v/graft-$v-$t.tar.gz"
  gh attestation verify "graft-$v-$t.tar.gz" --repo 404khai/graft   # optional: build provenance
  mkdir -p ~/.local/bin
  tar -xzf "graft-$v-$t.tar.gz" -C ~/.local/bin --strip-components=1 "graft-$v-$t/graft" "graft-$v-$t/graftd"
  ```

  With the GitHub CLI, match the target triple at the end of the asset
  name (`graft-<version>-<target>.tar.gz`); a pattern like
  `'*linux*x86_64*'` matches nothing. This fetches the latest release's
  archive and its `.sha256` (add a tag such as `v0.5.0` for another):

  ```sh
  gh release download --repo 404khai/graft --pattern '*x86_64-unknown-linux-gnu.tar.gz*'   # Linux x86_64
  gh release download --repo 404khai/graft --pattern '*aarch64-unknown-linux-gnu.tar.gz*'  # Linux aarch64
  gh release download --repo 404khai/graft --pattern '*aarch64-apple-darwin.tar.gz*'       # macOS arm64
  ```

- **Homebrew**: `brew install 404khai/graft/graft` (the `404khai/homebrew-graft` tap, updated on each release).
- **From source** (Rust 1.99): `cargo install --locked --git
  https://github.com/404khai/graft graft-cli graft-daemon`, or from a
  checkout, `cargo install --locked --path crates/graft-cli` and
  `--path crates/graft-daemon` (graftd serves virtual grafts).

`graft doctor` reports what this machine supports, and where Graft keeps
its state (`$GRAFT_HOME`): `~/.local/share/graft` on Linux, `~/.graft` on
macOS, or `~/Library/Application Support/graft` on a macOS install older
than 0.2.0, which keeps the home it already had. That last path contains a
space, so a script that reads it should quote it or set `GRAFT_HOME` to a
path without one. When reporting a bug, attach the file
`graft doctor --report` writes (read it first: it names paths on your
machine).

Graft sends no telemetry unless you opt in with `graft telemetry on`, and
even then only to an endpoint you set in `config.toml`; there is no
default. `graft telemetry show` prints exactly what would be sent:
command names, outcomes and error codes, coarse durations, version and
platform. Never arguments, names, paths or identifiers.

## Try it

```sh
graft doctor              # can this machine reflink?
graft init                # register this repository as a Root
graft new auth            # a graft checked out at HEAD
graft adopt ./scratch     # or register a workspace that already exists
graft exec auth -- git status   # run one command without changing directories
graft ls                  # name, base, state, changed, unshared disk, branch, last use
graft status auth         # what changed since the base
graft diff auth           # as a unified diff; --stat for a summary
graft diff                # in a graft, its diff; in Root, a summary of every live graft
graft ports               # which graft each listening TCP port belongs to
graft materialize auth --branch feat/auth --push   # its work, on a branch, pushed for review
graft prune auth          # refuses if work would be lost or a process is in it; --discard overrides
graft forget              # remove this Root's records; no file is touched
```

Deciding a cleanup costs nothing and changes nothing: `graft prune --all
--dry-run` says what pruning every graft would do, names the work it would
discard, and prints the bytes it frees beside the bytes Root and the layer
cache keep.

From outside the repository, use `graft exec auth --root /path/to/repo --
git status`. Every command takes `--root PATH`; from a directory that is
in no repository (say `/workspace`, holding `/workspace/repo`), graft uses
the one Root registered below it, and lists them if there are several. The command starts at the top of the graft, even if its path
contains spaces, and its exit status is returned unchanged. Arguments
after `--` are passed directly, without a shell. Like changing directories,
`graft exec` does not restrict writes; use `graft run` to confine an agent.

### Land a patch made elsewhere

When an agent works on another machine, bring its work into a graft under
this Root with git itself, through `graft exec`. The patch comes in on
stdin, so the path does not matter and nothing extra is written:

```sh
graft diff auth > auth.patch                   # on the other machine (or git diff / git format-patch)
graft exec auth -- git apply - < auth.patch    # here: all or nothing
graft exec auth -- git am < auth.patch         # a git format-patch series, kept as commits
```

`git apply` checks every hunk before it writes anything: if one does not
apply, it exits non-zero, names the file, and leaves the graft as it was.
Add `--3way` to apply what merges cleanly and leave conflict markers where
it does not; it needs the graft's own edits staged first
(`graft exec auth -- git add -A`), or it falls back to the strict apply. Applied files are ordinary
changes in the graft: `graft status`, `graft log`, `graft radar`,
`graft materialize` and `graft integrate` see them like any other edit.
`graft import` is for replacing a graft's files with a whole directory or
branch instead.

To stay in the graft for several commands, use `cd "$(graft path auth)"`.
Keep the quotes: older macOS installs may still use
`~/Library/Application Support/graft` instead of `~/.graft`. `graft path`
hands out a path only while the graft is live: a graft that has landed keeps
its mount, but nothing done there is integrated again, so `graft path`
refuses it and says so instead of letting an agent `cd` into a stale
checkout (and so does `graft run`, `graft exec`). `graft status` reports
such a graft as landed, with the branch and commit it landed on.

Checkpoint a graft and go back to it; a rewind can itself be undone:

```sh
graft ring auth before-refactor       # checkpoint; `graft ring auth --list`
graft rewind auth before-refactor     # go back; prints how to undo it
```

On reflink grafts a ring is a git snapshot of the working tree (ignored
files such as build outputs are left alone). Virtual grafts (`graft new
--backend fuse` on Linux, `--backend nfs` on macOS) ring their whole delta
as a metadata operation, and can also be forked: `graft bud auth auth-alt`.

Run an agent or any command so it can only write inside its graft (and a
private `TMPDIR`): writes to Root, other grafts or `$HOME` fail. Landlock on
Linux, Seatbelt on macOS; tool caches can be allowed in
[`graft.toml`](docs/blueprint.md#sandbox).

```sh
graft new auth -- claude                  # create a graft and start an agent in it
graft run auth -- claude                  # or codex, npm test, cargo build
graft run auth                            # your $SHELL, confined to the graft
```

This is the recommended way to start agents: they begin in the graft's
directory with `GRAFT_NAME` set, and cannot write outside it.

A Blueprint in `graft.toml` gives every graft its own ports, Postgres
database, Docker volumes and `.env` files, so two agents can run the same
app and its tests side by side: `graft new a --blueprint web`, then
`graft env a` ([reference](docs/blueprint.md#blueprintname)).

A dev server an agent starts by hand picks its own port, and two agents
ending up on 5173 and 5174 with nothing saying which is which is the usual
first collision of a parallel session. `graft ports` reads the process table
and names the graft behind every listening port — pid, command and working
directory — and `PORT="$(graft ports --free)"` gives the next port nothing
graft can see is holding. That is a reading, not a reservation: it proves no
known graft process holds the port, not that nothing on the machine will
take it first, and two agents asking at the same moment get the same answer,
so pass each its own `--from`. Where the process table cannot be read, graft
says nothing was checked instead of reporting the ports free.

See overlapping work while agents work, not at merge time: `graft radar`
lists grafts that changed the same file or the same function, type or
export (tree-sitter: Rust, TypeScript, Python, Go), and with a `[radar]
test` command it merges overlapping grafts in scratch checkouts and reports
tests that fail only when combined. It also says what each live graft would
touch — the paths it changed, with a count, every path with `--paths` — so a
scan answers "what is each of them doing", not only "do any two collide" (`graft init --radar` writes one for
Cargo, Go, npm/pnpm/yarn/bun and pytest projects). Each overlap also says
which base lines each graft changes — `disjoint: no-orbs 1 (247–248);
studio-eyes 2 (14, 201–203)` — so a file two agents share, changed in
different regions, reads as no collision; `--diff` prints those hunks as
`graft diff` does, and `--json` carries each graft's hunk count and ranges.
`graft radar --watch` keeps it current. Before integrating a batch, `graft radar --forecast a b c`
merges the set onto the target's head in memory, in that order, and names
every file that would conflict — between two grafts, or with Root.

Land finished grafts as ordinary git history: `graft integrate a b` merges
each graft onto the target's head in a scratch checkout (line merge, then
[Mergiraf](https://mergiraf.org) when it is installed), warns by name when
a landing would drop changes the target made since the graft's base, runs the
`[integrate] test` gate, and commits only if it passes. Before landing it flags live grafts
that overlap the ones it lands, as Radar sees them. With `--update-checkout`
Root's own branch is fast-forwarded too, and `--allow-dirty` lets another
thread's uncommitted work stay in Root as long as it is not in the files
being landed. A file one thread deleted and another changed lands with the
change rather than stopping the queue, and a deletion takes the files named
after it (a Godot `.uid`, a Unity `.meta`) so no landed tree points at a file
that is gone; both are reported in the landing's output. `graft queue` shows
what landed and why anything stopped; `graft queue --prune` lists the
requests that can never run again and removes them. A landing says what
Root's checkout holds afterwards, and `--json` carries it as `checkout`:
`current` (Root is at the landed commit), `uncommitted` (the landed paths sit
in Root staged but in no commit) or `not_updated` (the landing moved a ref,
not the checkout). `graft rebase b` brings
a live graft up to date. A graft that has landed can be opened again for a
review round: `graft reopen b` returns it to `live` on the branch it landed
on, so the fix commits land on top of what already landed instead of needing
a new graft ([ADR 0052](docs/decisions/0052-reopen-landed-graft.md)).
Until it is reopened, `graft status b` and `graft ls` say it is landed, and
the commands that would hand out its working tree refuse it
([ADR 0057](docs/decisions/0057-a-landed-graft-is-not-a-workspace.md)).
Its directory is still there, and an agent that keeps writing in it leaves
work no commit holds: `graft prune b` names those files and refuses, offering
`graft reopen b` to land them, until `graft prune b --discard` says to throw
them away ([ADR 0060](docs/decisions/0060-prune-refuses-work-it-would-discard.md)).

### Is this failure mine?

A suite that fails in your graft may have been failing on `main` all along.
`graft compare` answers that in one command, against a read-only view of any
revision:

```sh
graft compare auth --against origin/main -- pnpm playwright test
```

```
graft auth            exit   1  /home/u/.local/share/graft/roots/…/mounts/auth
ref   origin/main at 1a2b3c4  exit   0  /home/u/.local/share/graft/roots/…/mounts/ref-1a2b3c4d5e6f

verdict: yours — auth fails and ref-1a2b3c4d5e6f passes (1 failure only here)
  only auth: tests/login.spec.ts > signs in
```

Both sides run under the gate's confinement (their own tree, home and
`TMPDIR`), and the verdict is `pre-existing`, `yours`, `fixed`, `both pass`
or `different`; exit status is 0 when your tree adds no failure. Timing
figures, absolute paths and test line numbers are normalised; everything
else the command printed is compared as it is ([ADR 0081](docs/decisions/0081-ref-grafts-are-read-only-and-keyed-by-their-commit.md)).

The baseline itself is a *ref graft*: a read-only view of the commit a ref
resolves to, keyed by that commit, so the same revision is always the same
path and a ref that moves makes a new one.

```sh
B="$(graft ref origin/main)"          # one line: the path, ready to compose
grep -r TODO "$B"
graft diff auth --against origin/main # your delta against a pristine base
```

It is read-only in the kernel, not by convention: every write, rename and
delete is refused (`EROFS` on Linux, `EACCES` from the macOS NFS client),
and the commands that change a graft refuse
it by name. It holds no delta, so Radar does not see it and `graft ls` lists
it separately. Layers are shared from the layer cache rather than built
again, and `--clone-ignored web/node_modules` serves Root's installed
dependencies read-only for a repository that never declares them as a layer.

### Land a graft in one command

`graft land` is the landing path to reach for:

```sh
graft land api                # integrate onto the checked-out branch, commit, push
graft land api --no-push      # the same, stopping before the network
graft land api --dry-run      # integrate and gate, change nothing
```

It lands into the branch Root has checked out — the same merge, test gate
and commit as `graft integrate --update-checkout` — makes sure that branch
holds the landing as a commit, and pushes it to the upstream the branch is
configured to follow: no other remote, never with `--force`, never on a
branch without an upstream. Each step is reported, so nobody has to guess
whether the change is in a commit or on the remote:

```text
land api → main
  1. integrate: api → main 4f2a1c9ab3de (2 commits)
  2. commit: Root's main is at 4f2a1c9ab3de, nothing uncommitted
  3. push: origin/main now at 4f2a1c9ab3de
landed api on main; pushed to origin/main (4f2a1c9ab3de)
```

The commit step writes one only when the landing's files were left staged or
modified in Root, and that commit holds exactly those files, so another
thread's staged work is never swept into it. The failure paths are explicit
too: a graft with nothing to land stops before anything is committed
(`nothing_to_land`), a conflict leaves Root and the remote untouched, an
already-landed graft is reported and pushed so re-running after a rejected
push is the fix, and a refused push keeps the local commit and says to
`git pull --rebase` in Root and land again (`push_rejected`).
`graft integrate --commit` and `graft integrate --push` do the same, because
that is what crews type ([ADR 0058](docs/decisions/0058-land-commits-and-pushes.md)).

### Adopt a workspace that already exists

An agent that made its own checkout — a `git worktree add` by hand, a
checkout of Root made with git, or a plain copy of one — can be registered
where it is, instead of copying its files into a new graft:

```sh
graft adopt ./scratch                 # name it after the directory
graft adopt /work/wt --name api --from origin/main
graft status api                      # its changes, since the base it forked from
graft integrate api                   # lands them like any graft's
```

`graft adopt` never moves or rewrites files. A directory with no repository
of its own gets one written into it (a `.git` directory sharing Root's
object store), because that is what makes `status`, `diff` and `integrate`
see its changes. It refuses a directory that is Root, is inside Root or
`$GRAFT_HOME`, nests with another graft, or is a repository unrelated to
Root, since its commits could not land. `graft prune` on an adopted graft
removes the record and leaves the directory alone; when the directory holds
unlanded work, prune names it first and asks for `--discard`, since
forgetting the record would drop that work from the queue, radar and
landing. Inside a confined
`graft run`, a worktree of Root cannot commit (its git metadata lives in
Root's `.git`), so commit with `graft exec` or use a directory graft wrote
its own repository into. See
[ADR 0051](docs/decisions/0051-adopt-existing-checkout.md).


### One repository is one Root

A repository is registered as a Root once. A `git worktree` of it, or any
checkout sharing its git directory, is that Root: `graft init` there says
so rather than registering a second one. `graft root` prints the
repository's git directory next to the Root, so two Roots for one
repository are visible (both print the same `repository`), `graft ls` warns
about it, and `graft root --json` lists them under `second_roots`.

That happens when a Root was registered from a checkout that was removed or
moved, and the repository was registered again somewhere else. The old
record is no longer anything you can use, and `graft forget` removes it:

```sh
graft root --json                  # second_roots names the other Root, if any
graft forget 3cc34069              # its id, or the first characters of it
graft forget --path /work/wt       # or the repository it was registered from
```

`graft forget` deletes a Root's records under `$GRAFT_HOME` — its database,
blobs and layers — and touches no file outside it: the repository stays
where it is, and `graft init` registers it again if you need it back. It
refuses while the Root holds a graft, since a graft's work has to be landed
or discarded by `graft prune` first, which is the command that knows how to
tell. Prune also removes the graft's refs in the repository, so forgetting
normally leaves nothing behind; a prune or land that was killed can leave one
`refs/graft/*` entry that `graft forget` does not look for (KHA-10). See
[ADR 0074](docs/decisions/0074-one-repository-one-root.md).

Split a task before agents start: `graft plan task.md` reads the files and
symbols the task names, partitions them along the code's dependency graph
so tightly coupled files stay together, puts changes to shared hub files in
a first "contract" node, and orders the rest. `graft plan task.md --apply`
creates the grafts that are ready, each holding claims on its files; a
graft that touches another's claims is refused, by name.

Claims by hand work the same way: `graft claim auth src/billing` claims that
directory — every file under it, including ones created later, which a
sibling graft's write to is refused — and `graft claim auth lib.py::total`
claims one symbol. `graft claims` says what each claim covers.

### See grafts in your editor and git tools

Grafts are private repositories by default, so `git worktree list` and the
worktree pickers in editors, git clients and agent apps do not show them.
To make new grafts real git worktrees of Root, opt in once:

```toml
# $GRAFT_HOME/config.toml
[git]
worktrees = true
```

Grafts created from then on appear in `git worktree list` (and in every
tool that reads it) on a `graft-live/<name>/live` branch, so you can open one
and point an agent at it like any worktree. Their commits land in Root
straight away. Virtual grafts are listed as locked, so `git worktree
remove` leaves them to `graft prune`. Because they are ordinary worktrees,
git's rule applies: two worktrees cannot have the same branch checked out.
Existing grafts keep their layout; see
[ADR 0036](docs/decisions/0036-grafts-as-git-worktrees.md).

### Base grafts on the default branch

`graft new` starts a graft from Root's HEAD, and Root is usually on the
branch you were last working on, not the one pull requests target. When
that branch is not the repository's default branch (`origin/HEAD`, else
`origin/main`), `graft new` says so and how far apart they are, so a wrong
base is noticed before it becomes a wrong pull request:

```
graft: warning: graft auth was cut from Root's HEAD on feat/login at 1f3c9ab,
1 commit ahead of and 3 commits behind origin/main; so its pull request would
carry 1 commit origin/main does not have and miss 3 it has; create the next one
with `graft new <name> --from origin/main`, or set `[new] from = "origin/main"`
in config.toml
```

Pass `--from origin/main` to base one graft there, or set the base once
for every graft:

```toml
# $GRAFT_HOME/config.toml
[new]
from = "origin/main"
```

`graft ls --json` reports each graft's `base_ref` and its distance from the
default branch (`default_branch: {name, behind, ahead}`), so a stale graft
is visible without recreating it. An explicitly chosen base is never
warned about. See
[ADR 0073](docs/decisions/0073-warn-when-a-grafts-base-is-not-the-default-branch.md).

`graft ls` also names the branch a graft's work lands on and when it was
last used, so deciding what to prune needs no archaeology: BRANCH is the
branch a landed graft landed on, else the branch it was cut from, and
LAST USE is how long ago its newest file was written (the exact instant and
which source said so are in `--json` as `landing_branch`, `last_used_at`
and `last_used_source`). Neither column appears when no graft has one.

When space is the question, `graft doctor` accounts for it per Root: what
Root's working tree and `.git` hold, what Graft's own data holds (delta
blobs, layers, metadata), and every graft largest first with the bytes it
occupies, the bytes pruning it frees, and the bytes it shares with Root and
the layer cache — a graft's unchanged files and its dependency layers are
not its own to free. `graft prune --dry-run` reports the same split per
graft, so a cleanup can be priced before it is paid for. See
[ADR 0085](docs/decisions/0085-listing-names-branch-last-use-and-space.md)
and
[ADR 0087](docs/decisions/0087-a-dry-run-decides-as-the-prune-does.md).

### Use it from an agent (MCP)

`graft mcp` serves Graft to any MCP client over stdio: agents create
grafts, run commands in them, watch Radar and integrate, with destructive
calls needing `confirm: true`. The tools and resources are documented in
[docs/mcp.md](docs/mcp.md). Register the Root once with `graft init`, then
point your client at it:

- **Claude Code**: `claude mcp add graft -- graft mcp --root /path/to/repo`,
  or in the repository's `.mcp.json`:

  ```json
  { "mcpServers": { "graft": { "command": "graft", "args": ["mcp", "--root", "/path/to/repo"] } } }
  ```

- **Codex**: in `~/.codex/config.toml`:

  ```toml
  [mcp_servers.graft]
  command = "graft"
  args = ["mcp", "--root", "/path/to/repo"]
  ```

- **Cursor**: in `.cursor/mcp.json` (the same shape as `.mcp.json` above).

Dependency trees are built once and shared: declare them as layers in
`graft.toml` ([reference](docs/blueprint.md)), approve the build command once
with `graft trust`, and every graft after the first gets `node_modules` (or
`target/`) as a reflink in milliseconds. The first build prints one line;
its output is kept in `logs/` under the Root's directory (`graft new
--verbose` streams it instead, and a failed build shows it). `graft gc`
removes layers no graft uses.

`graft integrate` lands grafts as ordinary commits. Without an
`[integrate] test` in `graft.toml` grafts land untested, and it says so and
names the setting; `graft integrate --help` shows the snippet. Every
command `graft.toml` declares — layer builds, blueprint setup, the gate,
the resolver, Radar's check — runs under `bash` when it is on `PATH`
(`[shell] program` sets it for all of them, `[integrate] shell` and
`[radar] shell` narrow it), confined to its checkout plus a writable home
and temp directory of its own that never reach the commit; see
[docs/sandbox.md](docs/sandbox.md) for the whole environment contract.

`graft doctor` reports the platform, the filesystem the repository is on,
whether it supports reflinks (tested by cloning a scratch file), where
`$GRAFT_HOME` is, and whether FUSE and NFS are available.

On a filesystem without reflinks (ext4, for one) grafts copy files instead.
`graft new` warns about that once per Root, as the copy starts and with
its cost (file count and size); later grafts show it only in
their `N files reflinked, M copied` line. Set `copy_warning = "always"` or
`"never"` under `[fs]` in `config.toml` to change that.

## Measured results

From the benchmark harness (`bench/`), on a GitHub Actions `ubuntu-latest`
runner (AMD EPYC 9V74, 4 threads) on XFS with reflinks, three runs, medians
± spread, 16 agents each creating a workspace one after another, then
`npm ci --offline` and a passing `npm test` (the Phase 8 baseline, run
42113580319, before the 0.3.0 create and landing work; full tables in
[bench/results/](bench/results/)):

| fixture | method | create (median) | ready, later agents | disk added (16) | prune |
| --- | --- | ---: | ---: | ---: | ---: |
| small (1k files) | worktree | 75 ms | 425 ms | 124.4 MiB | 32 ms |
| | graft (reflink) | 123 ms | 250 ms | 11.8 MiB | 46 ms |
| | graft (FUSE) | 19 ms | 141 ms | 1.2 MiB | 6 ms |
| medium (20k files) | worktree | 1.29 s | 2.57 s | 3.0 GiB | 1.12 s |
| | graft (reflink) | 1.78 s | 1.91 s | 326.1 MiB | 1.15 s |
| | graft (FUSE) | 19 ms | 153 ms | 45.0 MiB | 6 ms |
| large (200k files) | worktree | 15.12 s | 15.56 s | 22.7 GiB | 7.63 s |
| | graft (reflink) | 10.55 s | 10.65 s | 1.9 GiB | 6.97 s |
| | graft (FUSE) | 18 ms | 135 ms | 1.1 MiB | 6 ms |

What this shows, and what it does not:

- Disk: grafts add 10× (reflink) to 20,000× (FUSE) less than worktrees.
- Virtual grafts create and prune in milliseconds whatever the repo size,
  and later agents are ready in about 140 ms.
- In this baseline reflink grafts lose to worktrees on create for small and
  medium repos, and the first graft of a fixture is slower than a worktree
  because it builds the shared `node_modules` layer. Since 0.3.0 that is no
  longer true from the second agent on, or at 10,000 files and up (below).
- Inside a workspace, reflink grafts match worktrees on builds and tests and
  on most commands, but `git commit` costs about 1.3× (15–20 ms) and searches
  and walks run 0–13% slower; FUSE and NFS grafts are 18–22× slower writing
  10,000 small files and 1.9–7× slower on searches, walks and cold builds.
  0.4.0's write path cut those writes from 16.75 s to 5.46 s in its own
  alternating A/B
  (#139; [the workload table](bench/results/linux-x86_64-xfs-2026-12-16/workloads.md)).
  The deferred performance phase targets these.
- macOS (APFS, on a runner VM that does not reproduce timings): on the large
  fixture an NFS graft creates in 49 ms against 24 s for a worktree and adds
  7.8 MiB against 5.5 GiB for four agents.

Since 0.2.1, the head-to-head suite in `bench/` measures a graft against
`git worktree add` on the same machine and volume
([`bench/results/linux-x86_64-xfs-2026-12-16/`](bench/results/linux-x86_64-xfs-2026-12-16/),
[`-2026-12-16-large/`](bench/results/linux-x86_64-xfs-2026-12-16-large/)): a
10,000-file tree creates in 262 ms against 764 ms and adds 6.0 MiB against
84.9 MiB; at 100,000 files, 2.37 s against 7.36 s and 61.6 MiB against
850.7 MiB. On ext4, where a graft copies, 100,000 files went from 4.3 s to
2.4 s against 6.3 s for `git worktree add`
([`linux-x86_64-ext4-copy-path/`](bench/results/linux-x86_64-ext4-copy-path/)).
Landing the 10,000-file tree with `graft integrate` went from 2.78 s to
1.52 s on XFS and 2.17 s to 1.03 s on ext4, a later landing in the same Root
takes 0.57 s, and `graft materialize --branch --push` went from 2.7 s to
0.37 s ([`integrate.md`](bench/results/linux-x86_64-xfs-2026-12-16/integrate.md)).
The remaining landing gap against `git merge --no-ff` plus the same gate is
a Root's first checkout and the replay of the graft's commits.

## Development

The toolchain is pinned in `rust-toolchain.toml`.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo deny check
```

Tests never touch your real `$GRAFT_HOME`. The privileged filesystem tests
(loop-mounted ext4, btrfs and XFS) run in CI; see
`crates/graft-fs/tests/privileged.rs` to run them locally on Linux.

Contributors, human or agent, start with [AGENTS.md](AGENTS.md).

## License

MIT: see [LICENSE](LICENSE). You may use, change and redistribute Graft,
including in commercial work, as long as copies keep the copyright notice and
the licence text. Contributions are accepted under the same licence.
