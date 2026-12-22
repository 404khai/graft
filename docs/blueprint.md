# Blueprint reference (`graft.toml`)

A Blueprint is the declarative recipe for a graft's environment. It lives in
`graft.toml` at the top of the repository and is read from the commit a
graft is created from, never from a working tree.

> Status: complete for this release: `[[layer]]`, `[sandbox]`, `[shell]`
> and `[blueprint.<name>]`.

`graft init` writes a starter `graft.toml` with every table below commented
out and explained where it sits, so the file exists and the schema is in front
of you before you need any of it. It is inert: a commented table configures
nothing until it is uncommented and committed, `graft trust` finds nothing to
approve in it, and an existing `graft.toml` is never touched. `graft init
--no-template` skips writing it.

Settings that are not part of a Blueprint — which backend new grafts use
(`[fs] backend`), and the ref `graft new` starts from when given no `--from`
(`[new] from`) — are per machine and live in `config.toml` under `graft home`,
whose path is the `config` line of `graft doctor`.

Starter files, kept parseable by a test: [`examples/rust-pnpm/graft.toml`](../examples/rust-pnpm/graft.toml)
for a Rust + pnpm monorepo (a shared `target/` layer, an offline pnpm
install from the shared store, and the caches `graft run` may write).

Unknown keys are errors. Every error names the file, line and column:
`graft.toml:2:8: layer path must not contain . or .. components`.

## `[[layer]]`

A layer is a directory tree built once per input hash and shared by every
graft, for example `node_modules`. See [ADR 0004](decisions/0004-layer-cache-and-build-trust.md).

```toml
[[layer]]
path = "node_modules"
inputs = ["package.json", "package-lock.json"]
build = "npm ci"
toolchain = "node --version"
```

| Key | Required | Meaning |
| --- | --- | --- |
| `path` | yes | Directory the build produces, relative to the top level. Must not be tracked in git, inside `.git`, or overlap another layer. |
| `inputs` | yes | Files whose contents (at the graft's base commit) determine the layer. At least one; none inside `path`. |
| `build` | yes | Shell command run in the graft's top level under the repository's shell ([`[shell] program`](#shell)), with `GRAFT_NAME`, `GRAFT_ID` and `GRAFT_LAYER` set and a scratch `HOME` and `TMPDIR` of its own ([the sandbox's environment contract](sandbox.md#layer-builds-and-blueprint-setup)). Must create `path`. Its output goes to `logs/layer-<key>.log` under the Root's directory (one line on stderr names it); a failed build shows its tail, and `graft new --verbose` streams it to stderr. |
| `toolchain` | no | Shell command run in Root's top level (the same shell and scratch home) whose stdout is part of the key, so a new compiler or runtime gets a new layer. |

The key also includes the OS and architecture.

### What happens on `graft new`

1. Each layer's key is computed. If a layer is missing from the cache, or
   declares a `toolchain`, its commands must be approved (below).
2. A missing layer is built in the new graft, moved into the cache, and
   reflinked back. A present layer is reflinked in without running anything.
3. Layer paths are added to the graft's `.git/info/exclude`, so they never
   show as changes and never block `graft prune`.

Writes to a layer inside a graft only change that graft's copy.

### Approving commands: `graft trust`

Graft never runs a command from `graft.toml` that you have not approved.
`graft new` refuses, lists the commands, and points to:

```sh
graft trust              # approve the layer commands in graft.toml at HEAD
graft trust --from REF   # ... at another revision
```

Approval covers the exact `path`, `build` and `toolchain` of a layer. Edit
any of them and the layer needs approval again.

### Removing unused layers: `graft gc`

```sh
graft gc             # remove layers no graft uses
graft gc --dry-run   # report only
```

Layers referenced by any graft are never removed. Layers being built by a
concurrent `graft new` are skipped.

## `[sandbox]`

`graft run <name> -- <command>` lets the command write only to its graft
and a private temp dir (`TMPDIR`). Tool caches outside the graft can be
made writable here ([ADR 0014](decisions/0014-sandboxed-run.md)):

```toml
[sandbox]
write = ["~/.cargo", "~/.npm"]
```

| Key | Required | Meaning |
| --- | --- | --- |
| `write` | no | Paths the command may write below. Absolute, or starting with `~/` for the user's home directory. Not `/` or `~` itself, no `.` or `..` components. A path that does not exist when the command starts stays read-only, with a warning. |

Like layer commands, each path must be approved once with `graft trust`;
`graft run` refuses and lists unapproved paths. The table is read from
the graft's base commit, so an agent cannot widen its own sandbox by
editing `graft.toml` in its graft. For one run, the operator can add a
path with `graft run <name> --write <path> -- <command>`.
`--dev-caches` adds the toolchain caches compilers and package managers
write to (macOS: the per-user cache and temp directories and SwiftPM's
caches; Linux: `~/.cache`). When a run fails on macOS, `graft run` lists
the writes the sandbox refused. SwiftPM cannot start its own sandbox
inside Graft's, so run it as `swift test --disable-sandbox`
([ADR 0029](decisions/0029-sandbox-denials-and-dev-caches.md)).

## `[shell]`

The shell that runs the repository's commands: a program name or an
absolute path. Without it, `bash` when it is on `PATH` and `sh` otherwise
([ADR 0055](decisions/0055-a-shell-and-home-for-builds-and-setup.md)).

```toml
[shell]
program = "bash"
```

It applies to every command in `graft.toml`: `[[layer]]` `build` and
`toolchain`, `[blueprint.<name>]` `setup`, the `[integrate]` gate and
resolver, and the `[radar]` check. `[integrate] shell` and `[radar] shell`
narrow it for those two. A shell named here must exist on the machine that
runs the command, and it is part of what `graft trust` approves: change it
and the commands that run under it need approving again.

## `[blueprint.<name>]`

A blueprint gives each graft its own runnable environment: ports, a
database, Docker volumes and networks, env files and environment
variables, plus setup commands ([ADR 0015](decisions/0015-blueprints.md)).

```sh
graft new a --blueprint web   # provision it with the graft
graft env a                   # print the resolved environment (secrets redacted)
graft env a --reveal          # ... with secret values
graft run a -- npm run dev    # commands get the environment
graft prune a                 # drops the database, volumes, networks and ports
```

```toml
[blueprint.web]
layers = ["node_modules"]
setup = ["npm run db:migrate"]
env_files = [".env.example", ".secrets"]

[blueprint.web.env]
DATABASE_URL = "postgres://localhost:{{env.PGPORT}}/{{service.db.database}}"
APP_URL = "http://localhost:{{port.app}}/"

[[blueprint.web.port]]
name = "app"
container_port = 3000

[[blueprint.web.service]]
name = "db"
kind = "postgres-template"
template = "app_dev"

[[blueprint.web.service]]
name = "cache"
kind = "docker-volume"
```

| Key | Meaning |
| --- | --- |
| `layers` | `[[layer]]` paths to apply. Without it, every layer applies. |
| `setup` | Shell commands run in order in the new graft under the repository's shell ([`[shell] program`](#shell)), confined like `graft run`, with the blueprint's environment and one scratch `HOME` and `TMPDIR` shared by the whole list ([the sandbox's environment contract](sandbox.md#layer-builds-and-blueprint-setup)). A failure removes the graft again. |
| `env_files` | Files to put into the graft. A path ending in `.example` or `.template` is a template in the graft's checkout, rendered to the same path without the suffix. Any other path is copied from Root's working tree (for ignored files such as `.secrets`). The table form `{ from = "...", to = "...", render = true }` covers the rest. |
| `env` | Environment variables, as templates. `graft run`, `graft env` and setup commands use them. `COMPOSE_PROJECT_NAME` defaults to `graft-<name>`. |
| `[[...port]]` | `name`, optional `container_port` (informational). A free loopback port is reserved per graft at `graft new` and kept until prune; `graft ports` lists it with the ports the graft's processes actually listen on. |
| `[[...service]]` | `name` and `kind`: `postgres-template` (needs `template`: `createdb --template` makes `<template>_<graft>`), `docker-volume` or `docker-network` (`docker ... create`, named per graft and labelled). Graft drives the `createdb`/`dropdb` and `docker` CLIs; libpq reads `PGHOST`, `PGUSER` and so on as usual. |

### Templates

`{{ name }}` placeholders and nothing else; `{{{{` writes a literal `{{`.

| Variable | Value |
| --- | --- |
| `graft.name`, `graft.id`, `graft.path`, `graft.blueprint` | The graft |
| `root.path` | Root's working tree |
| `port.<name>` | The graft's reserved port |
| `service.<name>.database` | A Postgres service's database |
| `service.<name>.name` | A Docker service's volume or network name |
| `env.<NAME>` | A variable of the environment `graft` runs in |

Unknown variables are errors with the file, line and column, in
`graft.toml` when it is parsed and in env file templates when they are
rendered: `conf/app.env.template:2:7: unknown template variable port.nope`.

### Approval

`graft trust` approves each setup command, each service, and each env
file copied from Root. `graft new --blueprint` refuses, listing what is
unapproved, until then. Rendered env files need no approval: they are
read from the graft's own checkout and written inside it.

## `[radar]`

The fast test command for Radar's behaviour checks ([ADR 0016](decisions/0016-radar.md)).
When two live grafts overlap, `graft radar --check` (or `--watch`) merges
them in scratch checkouts of their base and runs it in each graft's
changes alone and in both merged. A failure that only appears merged is
reported as a `behaviour` overlap.

```toml
[radar]
test = "cargo test -q --lib"
timeout_secs = 120
```

| Key | Meaning |
| --- | --- |
| `test` | Shell command, run confined in the scratch checkout's top level with `GRAFT_RADAR=1` ([the sandbox's environment contract](sandbox.md)). Approve it with `graft trust`. Without it, Radar reports path, symbol and merge-conflict overlaps only. |
| `timeout_secs` | How long one run may take (default 300). A run past it is killed and counts as failing. |
| `shell` | The shell that runs `test`: a program name or an absolute path, default `[shell] program`, else `bash` when it is on `PATH` and `sh` otherwise ([ADR 0053](decisions/0053-a-usable-gate-shell-and-home.md)). Changing it needs a new `graft trust`. |

Layers already in the cache are cloned into the scratch checkouts; Radar
never builds one.

### Turning behaviour checks on

Without a `test`, `graft radar` says behaviour checks are off and prints
the snippet for the project type it detects at the grafts' base. `graft
init` prints the same suggestion, and `graft init --radar` writes it to
`graft.toml` (`--radar="make test"` writes your own command instead):

| Detected by | Suggested `test` |
| --- | --- |
| `Cargo.toml` | `cargo test -q` |
| `go.mod` | `go test ./...` |
| `package.json` with a `test` script (not npm's placeholder) | `npm test`, or `pnpm test` / `yarn test` / `bun run test` from the lockfile |
| `pytest.ini`, `conftest.py`, or pytest config in `pyproject.toml`, `setup.cfg` or `tox.ini` | `python3 -m pytest -q` |

The first match wins, in that order. Init never prompts and never writes
`graft.toml` without `--radar`; it refuses when `graft.toml` already has a
`[radar]` table. The command still runs only after you commit `graft.toml`
and approve it with `graft trust`, for grafts based on that commit. Prefer
a fast subset (`cargo test -q --lib`) if the full suite is slow.

## `[integrate]`

How `graft integrate` lands grafts in Root ([ADR 0017](decisions/0017-integrate-queue.md)).

### Landing semantics

By default, integration preserves every commit since the graft's base, in
order, with its message and author. If the target has not moved, the original
commits are fast-forwarded; otherwise each is replayed through the merge and
resolver machinery, preserving parent relationships between replayed commits.
Merge commits apply their first-parent diff, including merge resolutions.
Uncommitted changes become one extra final commit, with
`--message` or a generated message. Only the final tree runs the test gate;
no Root ref moves unless it passes, and landing uses compare-and-swap.
`--squash` opts into one commit; its generated message lists all original
subjects and short hashes. `--message` overrides that generated message.
JSON includes `commits` and `commit_count`, retaining `commit` for the final
hash. Dry runs report candidate hashes without landing them.
The MCP equivalent is `squash: true`. There is deliberately no Blueprint
squash setting: `mode` selects the destination, not whether to discard history
([ADR 0041](decisions/0041-integrate-history.md)).

```toml
[integrate]
test = "cargo test -q"        # the gate: a failing run keeps the graft live
resolver = "./tools/resolve"  # optional: settles conflicts left after the merge
timeout_secs = 900
shell = "bash"                # optional: bash when present, else sh
mode = "commit"               # or "branch": land on refs/heads/graft/<name>
branch = "main"               # the target, if not Root's current branch
```

| Key | Meaning |
| --- | --- |
| `test` | Shell command run confined in the merged scratch checkout. Exit 0 lets the graft land; anything else stops it with the output in `graft queue`. Without it grafts land untested, and `graft integrate` says so (`note: no test gate configured; grafts land untested (set [integrate] test in graft.toml)`); `graft integrate --help` shows the snippet. |
| `resolver` | Shell command run when files still conflict after the line and structural merges, with `GRAFT_CONFLICTS` (newline-separated paths, each holding git conflict markers), `GRAFT_INTEGRATE_INFO` (a directory with `graft.diff`, `root.diff`, `graft.oplog`, and `task.md` from `--task`) and `GRAFT_NAME`. It must leave no conflict markers. |
| `timeout_secs` | Limit for the gate and the resolver (default 300). |
| `shell` | The shell that runs `test` and `resolver`: a program name or an absolute path, default `[shell] program`, else `bash` when it is on `PATH` and `sh` otherwise. A shell named here must exist on the machine that lands the graft, and changing it needs a new `graft trust` ([ADR 0053](decisions/0053-a-usable-gate-shell-and-home.md)). |
| `mode` | `commit` (default), `branch` (land on `refs/heads/graft/<name>` in Root), or `push`: as `branch`, then push it to `remote`, and with `pr = true` open a pull request into the target with `gh`. `push` is the only mode that uses the network. |
| `remote` | The remote `push` mode pushes to (default `origin`). |
| `pr` | With `mode = "push"`, open a pull request (default `false`). |
| `branch` | The target branch. `--onto` overrides it. |
| `sidecars` | `drop` (default) or `report`: what a deletion does with the files named after it, like `game/foo.gd.uid` beside a deleted `game/foo.gd` ([ADR 0054](decisions/0054-delete-modify-keeps-the-change.md)). `drop` deletes them with the file and lists them; `report` keeps them and lists them. |

Each run of the gate or resolver is confined to the merged checkout and a
writable home and temp directory of its own, outside the checkout and
removed afterwards, so a suite that writes under `$HOME`, `$XDG_*` or
`$TMPDIR` passes and cannot leak those files into a landed commit. What it
writes *inside* the checkout is part of the change, which is how a gate
generates files. [The sandbox's environment contract](sandbox.md) lists
every writable path and environment variable.

`graft trust` approves the gate and the resolver (including its `shell`);
an unapproved one stops the integration instead of being skipped. The table is read at the
target's head.
For one call, `graft integrate --test COMMAND` replaces `test` without a
commit or `graft trust` (it is the operator's command, not the
repository's), and `--create-branch` creates a missing target at Root's
HEAD ([ADR 0027](decisions/0027-per-call-integrate-options.md)).

Each file the graft changed is merged in turn: the side that changed it
wins, then `git merge-file`, then Mergiraf (`$GRAFT_MERGIRAF` or
`mergiraf` on `PATH`), then the resolver. Root's checked-out branch is
only moved with `--update-checkout`, which fast-forwards Root's clean
working tree. `--allow-dirty` (with `--update-checkout`) fast-forwards it
while it has uncommitted changes too, but only when none of those paths is
one the integration lands; those still stop it, named, as
`root_dirty_overlap`. Root's own edits are never discarded, merged or
committed ([ADR 0048](decisions/0048-allow-dirty-root-when-paths-are-disjoint.md)).

`graft queue` shows the queue; `graft queue --prune` lists the requests
that can never run again — their graft is gone, or is no longer live, so
`graft integrate` would refuse them — and removes them. Landed requests
stay unless `--all` is given, and `--dry-run` lists what would go
([ADR 0049](decisions/0049-prune-dead-integrate-requests.md)).

A file one side deleted and the other changed is not a conflict: the
change wins, in both directions ([ADR
0054](decisions/0054-delete-modify-keeps-the-change.md)). A file the graft
deleted that Root changed lands with Root's version, and one Root deleted
that the graft changed lands with the graft's version; the landing says
which, and the queue keeps the line. To remove such a file, delete it in a
graft based on the newer target. A deletion also drops the files named
after the deleted file (`sidecars`), so a landed tree holds no tracked
`game/foo.gd.uid` without its `game/foo.gd`.

A conflict names the steps that left it (`conflicts a line merge could not
resolve`, or `conflicts neither a line merge nor Mergiraf resolved`) and
never blames a tool that was not tried. When Mergiraf is not installed, a
conflict adds one note saying so, as a hint rather than a cause
([ADR 0050](decisions/0050-integrate-diagnostics.md)).

Replaying history one commit at a time can conflict on an intermediate
commit whose final content merges cleanly — a `wip:` state that a later
commit settles the same way the target did. That is no conflict of the
graft, so integrate falls back to landing its changes as one commit and
says so in the output. With a `resolver` that settles the commit, the
history is kept instead.

A landing that drops changes the target made since the graft's base — the
graft was behind the shared files it touches — is reported on stderr,
naming the graft and the files: `your branch is behind shared files you
touch: landing graft <name> drops changes <target> made since its base
<commit> to <paths>`. What
lands is unchanged; rebase onto the target to pick the changes up, or
check the merge kept them.

