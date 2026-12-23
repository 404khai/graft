# 0089: The commands a Captain's loop calls, over MCP

Status: accepted

## Context

An agent that orchestrates a crew runs the same three steps in a loop:
get a pristine baseline, ask whether a failure is its own, and land. Graft
has all three as commands — `graft ref`, `graft compare` and `graft land`
(ADR 0058, ADR 0081) — but `graft mcp` served none of them. A Captain
running over MCP had to shell out for `land`, or rebuild it from
`graft_integrate` plus a `git commit` and `git push` in Root: exactly the
three hand steps `land` exists to make one, and the ones ADR 0058 records
as failing in ways that look like success. `graft_compare`'s absence had
the same shape: the answer to "is this failure mine?" was available only
below the MCP layer, so an agent either shelled out or did not ask.

## Options considered

1. **Keep shelling out.** Costs the caller every safety property the MCP
   layer keeps: `confirm` on destructive calls, stdout kept apart from the
   command's own output, coded refusals, hints that name arguments rather
   than flags.
2. **Map the commands one-to-one and pass their JSON through.** Every
   check the CLI makes applies unchanged because the CLI is what runs.
   The cost is that the CLI's own surfaces win: `graft_compare` exits
   non-zero for `yours` and `different`, which the server would report as
   a failed call even though the verdict *is* the answer; `graft land`
   reports `landing_failed` for any failed step, hiding the request's own
   code (`root_not_clean`, `conflict`, ...).
3. **Map one-to-one, then shape the two results the CLI's exit status and
   codes misfit.** Compare returns its verdict JSON as a success whatever
   the command's status; land's error carries the failing request's code
   and a hint naming the MCP argument that gets past it.

## Decision

Option 3, for `graft_ref`, `graft_compare`, `graft_land`,
`graft_materialize` and `graft_ports`. Each tool runs its command exactly
as the CLI would, with the arguments its parameters name, so ref grafts
stay read-only, land keeps refusing a dirty Root, and `push` on
materialize demands `confirm`.

`graft_compare` returns `{verdict, graft, ref, only_graft, only_ref,
normalised}` — the verdict and the normalised evidence, not the command's
output — and `verdict: yours` or `different` is a successful call. A call
that could not compare (a revision that does not resolve, no virtual
filesystem, a graft that is not live) is a tool error as usual.

`graft_land` returns the CLI's JSON, and on failure the call's `code` is
the failing request's, with a hint such as `allow_dirty: true` or
`no_push: true`. This is derived in the MCP layer, in one function, so a
shell user keeps seeing `landing_failed` from the CLI.

## Consequences

- A Captain can run ref → compare → land over MCP with no shell and no
  lost safety checks.
- Two surfaces report a landing failure differently: the CLI's code is
  coarse, the MCP call's is the request's. Both carry the same JSON, and
  `mcp.rs`'s tests pin the MCP side.
- A client must read `verdict` rather than `isError` to know whether a
  comparison found the graft's failure. The tool description and
  `docs/mcp.md` say so.
- No existing tool's parameters or output changed.
