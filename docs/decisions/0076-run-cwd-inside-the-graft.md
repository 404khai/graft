# 0076: `graft run --cwd` is relative to the graft
Status: accepted

## Context

A field report (Astrix, `404khai/astrid`) runs monorepo packages with
`graft run`, which always started the command in the graft's root. Working in
a subdirectory meant `graft run auth -- sh -c "cd web && npm test"`, which
adds a shell to every call, loses the exit code of the command that matters
when a pipeline is involved, and hides which directory the command actually
ran in.

`graft run` already starts in the current directory when it is inside the
graft, so running `graft run` from inside the tree mostly worked; a helper
script calling it from elsewhere did not.

## Options considered

1. **Leave it to `sh -c "cd …"`.** No code, but a shell is not always
   desirable (arguments get re-parsed) and the failure mode of a wrong `cd`
   is a command that silently runs in the wrong place.
2. **`--cwd` as the process's own notion of a directory**: resolve a relative
   path against the caller's working directory. Predictable to a shell user,
   but the answer then depends on where the caller happens to be, which is
   exactly the confusion `graft path` just removed (ADR 0075).
3. **`--cwd` inside the graft**: a relative path is resolved against the
   graft's root, an absolute path must be inside the graft, and anything that
   leaves it is refused.

## Decision

Take option 3. `graft run <name> --cwd <dir>` (and `cwd` on `graft_run`)
starts the command in `<dir>`:

- a relative path is resolved inside the graft, so the answer does not depend
  on the caller's directory;
- an absolute path is accepted when it is inside the graft;
- `..`, an absolute path elsewhere, a symlink that points out of the graft,
  and a path that is not a directory are refused before the command starts,
  with the graft's path in the message (`outside graft <name>`), because a
  run's writes, delta and git checkout are the graft's and a command started
  in Root or outside every graft would be operating on files this run cannot
  journal;
- with no `--cwd`, the previous rule stands: the current directory when it is
  inside the graft (an agent's own shell), else the graft's root.

## Consequences

- `graft run auth --cwd web -- npm test` replaces
  `graft run auth -- sh -c "cd web && npm test"` for every monorepo package.
- A command cannot be started outside its graft's tree through `--cwd`; the
  sandbox's write policy and the op-log journal still agree with the directory
  the command started in.
- `--cwd` is a directory to work in, not a path that widens the sandbox:
  `--write` remains the flag for extra writable paths.
