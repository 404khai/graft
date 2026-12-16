# 0083: A port reading is not a reservation

Status: accepted

## Context

Parallel agents run dev servers inside their grafts. Three agents starting
`vite` by hand get 5173, 5174 and 5175 without a word about who owns what:
the port a process fell back to is invisible to `graft ls`, `graft radar` and
`git status`, and finding it took `lsof -p <pid> -d cwd`. A blueprint's
`[[...port]]` reserves a port per graft, but nothing reserved a port for a
server an agent started itself, in a graft without a blueprint or from an
outside directory.

`graft ports` answers "is this port mine?" from graft's own output. The hard
part is not the reading — `/proc/net/tcp` and `lsof` both list listeners and
the process behind them — it is what `--free` may claim once it has read.

## Options considered

1. **Reserve on demand, persisted in the store.** `graft ports --free` records
   the port against the asking graft in `graft_resources`, so two agents
   asking at once get two ports, and the same graft keeps its port for as
   long as it lives. Correct against other grafts, at the cost of a schema
   version and a record that outlives the process: a reservation is a claim
   about the future that graft cannot enforce, and one that has to be
   released when the graft is pruned, when the agent stops the server, or
   when it changes its mind.
2. **Scan and report only** (chosen). Pick the lowest port at or above
   `--from` that no process graft can see is listening on and no live graft
   has reserved by blueprint, and say plainly that this is a reading of this
   moment.
3. **Bind it and hand over the socket.** Racy in a different way, and it
   takes the port out of the caller's hands: the server that wants it is a
   child process, not graft.

## Decision

`graft ports` lists every listening TCP port with its pid, command and the
graft whose directory holds the process's working directory. `graft ports
--free` prints one port nothing is listening on and no live graft has
reserved, plus a note on stderr saying what that does and does not promise.
It keeps no state: nothing is written to the store, and no port is held.

The reading is the same one `graft prune` uses to refuse removing a graft a
process is working in (ADR 0074), in one module: `/proc` and `lsof` for both
questions, with `GRAFT_INUSE_SCANNER=proc|lsof|off` overriding the choice.

## Consequences

- `--free` proves that no *known* graft process holds the port, not that
  nothing on the machine will take it: another agent asking at the same
  moment gets the same answer, and any process may bind it first. The help,
  the stderr note and the ADR say so; `--from` is how a caller keeps two
  agents apart today. Make the port a real reservation only when a caller
  needs stability across restarts, and then say what happens when the server
  is stopped.
- Neither reading is complete. On Linux another user's process is invisible,
  so the reading counts the listening sockets it saw in `/proc/net/tcp` but
  could not attribute and reports that number; `lsof` without root silently
  omits other users' processes, so the count is null there rather than a
  false zero. A reading that cannot look at all fails with `ports were not
  checked` instead of printing an empty table or naming a port.
- Attribution is by working directory, so a server started from outside its
  graft (`graft exec web -- npm run dev` keeps the caller's directory) is
  listed as outside every graft. That is the same rule `prune` uses, and it
  is the directory a person would inspect with `lsof` themselves.
- The listing includes landed grafts' trees: a server started before a
  landing can still be running in that directory, and it still needs a port.
