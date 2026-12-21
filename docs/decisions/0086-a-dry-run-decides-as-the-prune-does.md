# 0086: A dry run decides with the same code as the prune it describes
Status: accepted

## Context

A field report (OSS crew, MONI-1, graft 0.4.0, fourteen Roots and 52 GB on a
laptop) named `graft prune --dry-run` as the single thing that would most
improve their day: agents finish work in grafts all day and nobody can see
the cost of cleaning up before paying it. `graft prune` either removes a
graft or refuses, so the only way to ask "what would this do?" was to run it
and lose the answer.

A dry run is worthless if it disagrees with the command it describes. The
checks it must reproduce are not trivial: a process working in the tree
(ADR 0077), uncommitted changes, commits Root does not have, a landed
graft's stale tree written to after it landed (ADR 0060), and whether a
branch already saves the work. Reimplementing them beside `prune` would
guarantee drift, and drift here means someone deletes 26 GB believing the
dry run's answer.

## Options considered

**A second implementation that inspects and reports.** Cheapest to write and
the most likely to lie within a release: every future change to a refusal
would have to be made twice, and a dry run that missed a new check would
report "would prune" for a graft the real command refuses.

**Reuse the whole prune path and stop before writing.** Every check in
`prune` builds an error or a decision and only then writes: the state, the
blueprints, the unregister, the move aside, the pin, the record. Splitting
the deciding half out as `decide()` — which returns the *same* `anyhow::Error`
a real refusal returns, built by the same `in_use` and `would_lose` functions
— makes the dry run print the real refusal's words rather than a paraphrase,
and leaves one place to change.

**Settle a virtual graft before deciding.** A virtual graft's newest writes
may sit in the FUSE client, unjournaled; a real prune flushes them first
(ADR 0068) so its change set is whole. Flushing the client is itself what
journals those pages, so a dry run does not do it: it reads the delta as
journaled, through the same daemon `sync` every reader makes (`graft log`,
`graft status`, `graft diff`). That sync journals writes graftd already
holds — the agent's writes, which the next read command would journal
anyway — and it is what makes the change set a person is deciding on
complete. What a dry run never does is flush pages nobody has written yet,
and a real prune reads the delta again with a flush before it acts.

**Freed bytes counted by the dry run.** A graft's files are reflinks of
Root's and its layers are reflinks of the layer cache, so "frees 26 GB" can
be a lie by 26 GB. `graft doctor` already answers this (ADR 0085). The one
walk `tree_usage` performs moves into `space::usage`, and both commands read
the split from it: `freed_bytes` is unshared blocks, `shared_bytes` is what
Root or the layer cache still holds, and the dry run prints both side by
side rather than the total on disk.

**Several names and `--all`.** The report's workflow is "which of these can
go?", which is a question about a set. The checks run per graft and one
refusal must not stop the rest, so the command became a report: each graft
pruned, each refusal named, and an exit status of 0 only when every graft
addressed would go (or went). A single name still answers with its own
error, as it always has.

## Decision

`graft prune` is split into `decide()` and `prune_one()`; the dry run runs
`decide()` for each named graft (or every graft of the Root with `--all`) and
prints the decision, the facts of any refusal, the processes found, and the
freed/shared split from `space::usage`, then exits non-zero if any graft
would be refused. It writes no state, no pin, no move aside and no journal
entry of its own; the one thing it can leave behind is the empty
`$GRAFT_HOME` scratch directory a refusing prune already creates when it
asks whether a branch saves the work.

## Consequences

A refusal's words cannot drift from the dry run's, because they are the same
error. `--json` reports one object per graft with the structured facts
(`discarded_files`, `discarded_commits`, `processes`, `freed_bytes`,
`shared_bytes`) so an agent needs no text parsing, and `graft_prune` gains
`dry_run` for the same reason. Freed bytes are now computed in one place for
doctor, `graft ls` and prune.

A dry run of a virtual graft is a reading taken without a flush, so a write
still in the client's page cache is not counted against it; the real prune
settles before it decides. Measuring is not free: a dry run walks every
graft's working tree, which is seconds on a 26 GB tree and the price of an
honest number. Real prunes do not walk, so nothing was added to the path a
person pays for.
