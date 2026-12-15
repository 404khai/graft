# The sandbox's environment contract

Graft runs repository commands under a sandbox: `graft run <name> -- CMD`,
Integrate's `[integrate] test` gate and resolver, and Radar's `[radar] test`
behaviour checks. This page says exactly what such a command may write,
what it may not, and what Graft puts in its environment, so a suite that
needs a home or a temp directory does not have to guess (ADR 0014, ADR
0053).

`[[layer]] build` and `toolchain` commands, and `[blueprint.<name>] setup`
commands, are the repository's commands too. They get the same home, temp
directory and shell as the gate, and patchy sandboxing of their own: setup
runs confined like `graft run`, layer builds are not confined. See
[Layer builds and blueprint setup](#layer-builds-and-blueprint-setup).

The mechanism is [Landlock](https://landlock.io/) on Linux and Seatbelt
(`sandbox-exec`) on macOS. Both restrict **writes** only: reads are
unrestricted, so a command can still read the toolchain, `/usr`, and
anything else on the machine. Network access is unrestricted.

## What a command may write

| Area | `graft run` | Gate, resolver, Radar check |
| --- | --- | --- |
| The checkout it runs in (the graft's working tree, or the merged scratch checkout) | yes | yes |
| Its home directory, `$HOME` | no (the real home is read-only) | yes, a per-run directory |
| `$TMPDIR` / `$TMP` / `$TEMP` | yes, `tmp/<graft-id>/` under `$GRAFT_HOME` | yes, a per-run directory |
| `$XDG_CONFIG_HOME`, `$XDG_CACHE_HOME`, `$XDG_DATA_HOME`, `$XDG_STATE_HOME`, `$XDG_RUNTIME_DIR` | no | yes, inside the per-run home |
| `[sandbox] write` paths in `graft.toml`, `graft run --write` | yes | no (yes for blueprint setup) |
| `graft run --dev-caches` paths | yes | no |
| Git's object store of Root | create-only (new objects, no edits) | not writable |
| Everything else, including the real `$HOME`, `/tmp`, other grafts, and other Roots | no | no |

Anything outside those areas that a command writes fails with
`EACCES`/`EPERM` at the point of the write. A command that ignores the
error and exits 0 still counts as a pass; Graft does not inspect what was
refused.

## The gate's home and temp directory

Each gate, resolver run, and Radar check gets a directory of its own,
created under `$GRAFT_HOME/roots/<root-id>/tmp/scratch-<pid>-<nanos>/`
(mode 0700), removed when the run ends, and — this is the point — **outside
the checkout**. So a suite that writes an engine's `user://` data, a
compiler cache, or a log under `$HOME` passes, and none of it can be
committed: only what is written inside the checkout becomes part of the
landed tree, and the gate's home is not in it.

Because the home is empty, nothing is carried over from the operator's
home: `~/.cache/pip`, `~/.cargo/registry`, `~/.npm` and the like start
empty for every run. `$GRAFT_SANDBOX_REAL_HOME` names the operator's home,
read-only, for a command that needs to read something in it by path. Tool
caches that must be warm belong in a layer (`[[layer]]` in `graft.toml`)
or in a `[sandbox] write` path used with `graft run`.

## Layer builds and blueprint setup

A blueprint's `setup` commands and a layer's `build` and `toolchain`
commands need a home and a temp directory for the same reason a suite
does: `cargo` writes `~/.cargo`, `npm` writes `~/.npm`, a generator writes
`$TMPDIR`. Both get one (ADR 0055), created under the Root's `tmp/` —
outside the graft, so nothing written there can land — and removed when
the command finishes:

- **Blueprint setup** runs exactly like `graft run` inside the graft:
  confined to the graft, its `tmp/<graft-id>/` and the `[sandbox] write`
  paths, plus the scratch home below. A setup command that writes a
  module index, a compiler cache or an engine's `user://` data passes.
  All the setup commands of one blueprint share one scratch home, so the
  second sees what the first fetched.
- **Layer builds** are not confined (they run in the new graft's tree and
  may write wherever the operator can; this page documents what Graft
  gives them, not a limit it enforces). Their `$HOME` and `$TMPDIR` point
  into a scratch home of their own, so a build neither fails on a home it
  cannot write nor leaves a cache in the operator's home, and two
  concurrent `graft new` runs cannot collide in one.

Either way the shell is the repository's, from `[shell] program` (below),
and `$GRAFT_SANDBOX_REAL_HOME` names the operator's home, read-only, for a
build that needs to read something in it by path.

```
$GRAFT_HOME/roots/<root-id>/tmp/scratch-<pid>-<nanos>/tmp/        TMPDIR, TMP, TEMP
$GRAFT_HOME/roots/<root-id>/tmp/scratch-<pid>-<nanos>/home/       HOME, XDG_*
$GRAFT_HOME/roots/<root-id>/tmp/scratch-<pid>-<nanos>/run/        XDG_RUNTIME_DIR
```

A build's home starts empty, so a cache the operator has in `~/.cargo` or
`~/.npm` is not there and a build that needs one fetches it again (the
layer is built only when its key is missing, so that happens once per
lockfile or toolchain change). A cache that must survive belongs in a
`[[layer]]`, which is cached by input hash.

## What Graft sets

| Variable | Value |
| --- | --- |
| `HOME` | the run's own home (gate, resolver, Radar check, layer build, blueprint setup); unchanged for `graft run` |
| `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` | `$HOME/.config`, `$HOME/.cache`, `$HOME/.local/share`, `$HOME/.local/state` inside the run's own home |
| `XDG_RUNTIME_DIR` | a mode-0700 `run/` beside the run's home |
| `TMPDIR`, `TMP`, `TEMP` | the run's temp directory |
| `GIT_CONFIG_GLOBAL` | the operator's `$HOME/.gitconfig` when it exists and the caller set nothing, so commits inside a run keep their identity |
| `GRAFT_SANDBOX_HOME` | the run's home area (gate, resolver, Radar check, layer build, blueprint setup) |
| `GRAFT_SANDBOX_REAL_HOME` | the operator's home, for reading by path |
| `GRAFT_RUN` | the run's session id (`graft run` only) |
| `GRAFT_NAME`, `GRAFT_ID` | the graft's name and id (`graft run`) |
| `GRAFT_INTEGRATE` | `1` in the test gate |
| `GRAFT_LAYER` | the layer's path (`[[layer]]` build and toolchain commands) |
| `GRAFT_CONFLICTS`, `GRAFT_INTEGRATE_INFO` | the resolver's conflicting paths and its input directory (outside the checkout) |
| `GRAFT_RADAR` | `1` in a Radar behaviour check |

The working directory is the top of the checkout.

## The shell

Repository commands in `graft.toml` run under `bash` when it is on `PATH`
and `sh` otherwise, so arrays, `[[ ... ]]` and `local` work as they do in
an agent's terminal — on Debian and Ubuntu `/bin/sh` is `dash`, which
rejects them. `[shell] program` sets the shell for every one of them at
once; `[integrate] shell` and `[radar] shell` narrow it for the gate and
the resolver, and for the behaviour check:

```toml
[shell]
program = "bash"      # bash when present, else sh
```

A shell named in `graft.toml` (`sh`, `zsh`, an absolute path) must exist on
the machine that runs the command, and changing it changes what
`graft trust` approves: the shell is part of what an approved layer build,
setup command, gate or resolver is. A failing command's message names the
shell that ran it, and a shell syntax error adds a line naming the setting
— `[shell] program` for a layer build, `[integrate] shell` for the gate.

## Differences between the platforms

- **Linux (Landlock)**: every write right Graft needs is enforced on
  kernels with ABI 3 and later. `graft doctor` reports the mechanism and
  the kernel's ABI gap. Landlock records no denials anyone can read, so a
  refused write shows up only in the command's own error output.
- **macOS (Seatbelt)**: the same policy, and denials are logged: after a
  failed `graft run`, the paths that were refused are reported. Git's
  object store is exactly create-only there (new `tmp_*` files may be
  removed and renamed into place; existing objects may not be touched).
  Caches that macOS resolves through `confstr(3)` (`$TMPDIR` from
  `confstr`, `$DARWIN_USER_CACHE_DIR`) still point at the real directories
  and stay read-only, which is what `graft run --dev-caches` widens.
- **Other platforms**: `graft run` refuses, because there is no mechanism
  to confine a command.

## Failure modes worth knowing

- A suite that needs a writable home now has one. Redirecting `$HOME` into
  the checkout yourself (`HOME=$PWD/.gate-home`) is not needed, and it
  fails the other way: what the gate writes inside the checkout is part of
  the change being landed (that is how a gate generates files), so such a
  directory lands.
- `sh: 1: [[: not found` or `Syntax error: "(" unexpected` means a
  bash-only construct reached a non-bash shell. It should not happen with
  the default; if the project pins `shell = "sh"` (or
  `[shell] program = "sh"`), use bash syntax only or pin `bash`.
- A command that needs a cache the run's home no longer has (`~/.cargo`,
  `~/.npm`) fetches it again, or fails without a network. Put it in a layer
  or widen the sandbox with `[sandbox] write` and `graft run`.
