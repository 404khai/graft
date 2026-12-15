# The sandbox's environment contract

Graft runs repository commands under a sandbox: `graft run <name> -- CMD`,
Integrate's `[integrate] test` gate and resolver, and Radar's `[radar] test`
behaviour checks. This page says exactly what such a command may write,
what it may not, and what Graft puts in its environment, so a suite that
needs a home or a temp directory does not have to guess (ADR 0014, ADR
0053).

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
| `[sandbox] write` paths in `graft.toml`, `graft run --write` | yes | no |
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

## What Graft sets

| Variable | Value |
| --- | --- |
| `HOME` | the run's own home (gate, resolver, Radar check); unchanged for `graft run` |
| `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` | `$HOME/.config`, `$HOME/.cache`, `$HOME/.local/share`, `$HOME/.local/state` inside the run's own home |
| `XDG_RUNTIME_DIR` | a mode-0700 `run/` beside the run's home |
| `TMPDIR`, `TMP`, `TEMP` | the run's temp directory |
| `GIT_CONFIG_GLOBAL` | the operator's `$HOME/.gitconfig` when it exists and the caller set nothing, so commits inside a run keep their identity |
| `GRAFT_SANDBOX_HOME` | the run's home area (gate, resolver, Radar check) |
| `GRAFT_SANDBOX_REAL_HOME` | the operator's home, for reading by path |
| `GRAFT_RUN` | the run's session id (`graft run` only) |
| `GRAFT_NAME`, `GRAFT_ID` | the graft's name and id (`graft run`) |
| `GRAFT_INTEGRATE` | `1` in the test gate |
| `GRAFT_CONFLICTS`, `GRAFT_INTEGRATE_INFO` | the resolver's conflicting paths and its input directory (outside the checkout) |
| `GRAFT_RADAR` | `1` in a Radar behaviour check |

The working directory is the top of the checkout.

## The shell

Repository commands in `graft.toml` run under `bash` when it is on `PATH`
and `sh` otherwise, so arrays, `[[ ... ]]` and `local` work as they do in
an agent's terminal — on Debian and Ubuntu `/bin/sh` is `dash`, which
rejects them. `[integrate] shell` and `[radar] shell` pin another shell
(`sh`, `zsh`, an absolute path); a shell named there must exist on the
machine that runs the command, and changing it changes what `graft trust`
approves. A failing command's message names the shell that ran it, and a
shell syntax error says so and names the setting.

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
  the default; if the project pins `shell = "sh"`, use bash syntax only or
  pin `bash`.
- A command that needs a cache the run's home no longer has (`~/.cargo`,
  `~/.npm`) fetches it again, or fails without a network. Put it in a layer
  or widen the sandbox with `[sandbox] write` and `graft run`.
