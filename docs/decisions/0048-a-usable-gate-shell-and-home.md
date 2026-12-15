# 0048: A usable home and shell for the integrate gate
Status: accepted

## Context

The André (CAPY-1) field report, wave 2, on graft v0.2.1, with a Godot
project and ~25 agent threads on one Root:

- The gate ran confined to its scratch checkout, which was the whole
  writable policy. Godot writes a `user://` cache and logs under `$HOME`,
  so every gate run failed with `mkdir: cannot create directory
  '/home/user/.local/share/godot': Permission denied`, and a suite that had
  actually passed reported `FAILED (exit 1)`. Redirecting `HOME` and the
  XDG variables into the checkout made it pass — and leaked a `.gate-home/`
  directory into a landed commit, because what the gate writes inside the
  checkout is deliberately part of the change (a gate may generate files).
- `run_scratch` ran repository commands under `sh -c`. On Debian and Ubuntu
  `sh` is `dash`: an agent's gate using arrays or `[[ ... ]]` died with
  `sh: 1: Syntax error: "(" unexpected`, and nothing named a shell setting.

Reproduced on main 83a3b48 with a fixture Root before changing anything.

## Options considered

- **Home:** (A) make the real `$HOME` writable — breaks the guarantee that
  a run writes only inside its own area, and lets two grafts' gates collide
  in one cache. (B) a per-run home and temp directory inside the writable
  policy, outside the checkout, created and removed by Graft. (C) document
  the redirect-into-the-tree workaround — it is what leaks, and it hides
  the failure from the operator.
- **Shell:** (D) always `bash`, requiring it on every machine. (E) always
  `sh`, POSIX-only, which is the bug. (F) `bash` when present, else `sh`,
  with `[integrate] shell` to pin one. (G) detect bashisms and rewrite the
  command — magical, and wrong for scripts the command calls.

## Decision

B and F.

- `tmp/scratch-<pid>-<nanos>/` under the Root, mode 0700, holding `home/`
  (with `.config`, `.cache`, `.local/share`, `.local/state`), `tmp/` and
  `run/`. It joins the sandbox policy, `HOME`, `XDG_CONFIG_HOME`,
  `XDG_CACHE_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`,
  `TMPDIR`, `TMP` and `TEMP` point into it, and it is removed when the run
  ends. `GRAFT_SANDBOX_HOME` names it; `GRAFT_SANDBOX_REAL_HOME` names the
  operator's home for reads by path. `GIT_CONFIG_GLOBAL` keeps pointing at
  the operator's `~/.gitconfig` when it exists, so a gate that commits
  keeps its identity.
- The gate's own log and the resolver's `GRAFT_INTEGRATE_INFO` move into
  that area too, out of the checkout, so no Graft-owned file can be
  committed by accident.
- Repository commands run under `bash` when it is on `PATH`, else `sh`.
  `[integrate] shell` and `[radar] shell` pin a program; the resolved path
  is in the approval hash, so changing it needs `graft trust`. A failing
  command names the shell that ran it, and a syntax-error-shaped failure
  adds a hint naming the setting.
- `docs/sandbox.md` writes down the whole contract: writable and denied
  paths, environment variables, platform differences, and failure modes.

## Consequences

- A gate that needs a writable home passes, and the `.gate-home/` class of
  leak is gone: a gate's home is not in the tree at all.
- What a gate writes *inside* the checkout still lands, deliberately. That
  is the codegen case (`integrate_preserves_successful_gate_edits_in_a_final_commit`).
- The gate's home starts empty, so caches the operator has in `~/.cargo`,
  `~/.npm` or `~/.cache` are not there. That is not a regression — writes
  to those were refused before — but a gate that needs one now has two
  supported answers: a `[[layer]]`, or `[sandbox] write` with `graft run`.
- macOS caches resolved through `confstr(3)` (`$DARWIN_USER_TEMP_DIR`,
  `$DARWIN_USER_CACHE_DIR`) still point at the real, read-only directories;
  `graft run --dev-caches` is the existing way to widen those, and it does
  not apply to the gate.
- `bash` is the effective default on machines that have it, so a gate
  written for POSIX `sh` must keep working under bash, which it does;
  pinning `shell = "sh"` is available for the reverse.
- Tests: `a_gate_gets_a_writable_home_outside_the_checkout`,
  `a_scratch_home_never_reaches_a_landed_commit`,
  `a_gate_runs_under_bash_when_it_is_available`,
  `a_gate_names_its_shell_and_how_to_change_it`,
  `the_shell_is_part_of_what_the_gate_approves`,
  `a_behaviour_check_runs_under_bash_with_a_writable_home`, plus unit tests
  for shell resolution and the `shell` key's parsing.
