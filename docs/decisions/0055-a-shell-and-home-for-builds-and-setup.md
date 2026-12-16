# 0055: A shell and a scratch home for layer builds and blueprint setup
Status: accepted

## Context

ADR 0053 gave Integrate's test gate, its resolver and Radar's behaviour
checks a writable home and temp directory of their own, and a real shell.
The repository's other commands were left behind:

- `[blueprint.<name>] setup` runs through `graft run`'s policy: confined to
  the graft, its `tmp/<graft-id>/` and the `[sandbox] write` paths, with
  the operator's `$HOME` read-only. A setup command that writes a module
  index, a compiler cache or an engine's `user://` data therefore failed
  with `mkdir: cannot create directory '/home/user/.local/share/…':
  Permission denied` — the André (CAPY-1) failure, one table over.
- `[[layer]] build` and `[[layer]] toolchain` ran `sh -c` with whatever
  environment `graft` inherited. With a writable home they quietly wrote
  into the operator's `~/.cargo` or `~/.npm`, where two concurrent
  `graft new` runs collide and where nothing is ever cleaned up; with a
  read-only home (a container, CI, a parent sandbox) they failed the same
  way the gate did. Reproduced on main dcfb3ab with `$HOME` made
  read-only: `mkdir: cannot create directory '…/layer-cache': Permission
  denied`, and a build using `arr=(one two)` died with
  `sh: 1: Syntax error: "(" unexpected`.

## Options considered

- **Where the shell setting lives.** (A) `[blueprint.<name>] shell` for
  setup plus `[[layer]] shell` per layer: precise, but a five-layer
  repository repeats one fact five times, and layers are shared between
  blueprints, so the scope is wrong. (B) `[shell] program`: one shell for
  every command in `graft.toml`, with the shipped `[integrate] shell` and
  `[radar] shell` narrowing it. (C) a fourth spelling per table
  (`[setup] shell`, `[layer] shell`, …), which is A with more names.
- **Where a build's home lives.** (D) the operator's home, made writable:
  the collisions and dirt that caused this report. (E) no home, and a
  documented redirect into the graft: what leaks files into the change.
  (F) the same scratch home the gate gets, under the Root's `tmp/`,
  outside the graft, with the operator's home reachable read-only.
- **Whether to confine layer builds.** (G) put builds under the sandbox
  too. That is a real change in what builds may do (a build that writes
  `/tmp`, a system SDK cache or `~/.cache` would start failing, with no
  `[sandbox] write` escape for layers), and this report is about the home
  and the shell; layer builds stay unconfined, and `docs/sandbox.md` says
  so.

## Decision

B and F, without G.

- `[shell] program` is the shell for every repository command:
  `[[layer]]` `build` and `toolchain`, `[blueprint.*] setup`, the
  `[integrate]` gate and resolver, and the `[radar]` check.
  `[integrate] shell` and `[radar] shell` keep working as the narrower
  setting, and `parse_integrate`/`parse_radar` fold the shared one in, so
  every existing call site and approval hash sees one value.
- The shell is part of what `graft trust` approves, as it is for the gate:
  the configured name (never the resolved path, which differs per machine)
  joins `command_hash` for a layer — appended only when it is set, so
  approvals recorded before this ADR stay valid and layer keys do not move
  — and the setup item text (`setup \`…\` (shell bash)`).
- Each layer build, toolchain command and blueprint setup gets a
  `tmp/scratch-<pid>-<nanos>/` home under the Root, created and removed by
  Graft, and `HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`,
  `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`,
  `TEMP` and `GRAFT_SANDBOX_HOME` point into it.
  `GRAFT_SANDBOX_REAL_HOME` names the operator's home, read-only, and
  `GIT_CONFIG_GLOBAL` keeps pointing at their `~/.gitconfig`.
- Blueprint setup commands run confined as before (`graft run`'s policy,
  including `[sandbox] write`), with the scratch home added to what they
  may write; the whole list of a blueprint's setup commands shares one
  home, so the second sees what the first fetched.
- `docs/sandbox.md` and `docs/blueprint.md` write the contract down.

## Consequences

- A setup command that writes under `$HOME` passes, with the operator's
  home untouched; a layer build does the same and no longer writes into
  or races on the operator's caches.
- A build's home starts empty, so a warm `~/.cargo` or `~/.npm` is not
  there: the registry is fetched again the first time a layer is built for
  a new key. That is bounded by the layer key (once per lockfile or
  toolchain change) and is the price of not letting builds write the
  operator's home. A cache that must persist belongs in a layer.
- Adding `[shell] program` re-opens the approval of every command that
  runs under it, which is intended: the shell changes what runs.
- Layer builds remain unconfined; a build can still write wherever the
  operator can. Confining them is a separate decision with its own
  escape hatch (`[sandbox] write` for layers).
- Tests: `a_layer_build_gets_a_writable_home_and_temp_dir`,
  `a_build_command_runs_under_bash`, `a_named_shell_runs_the_build_and_is_approved`,
  `a_setup_command_gets_a_writable_home_and_temp_dir`,
  `a_setup_command_runs_under_bash`, plus unit tests for the `[shell]`
  table, its precedence, and its place in the approval hash.
