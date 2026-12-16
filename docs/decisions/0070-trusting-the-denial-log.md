# 0070: Reporting only denials the unified log can vouch for
Status: accepted

## Context

ADR 0029 has `graft run` read Seatbelt denials from the unified log by
querying `log show` for the run's tag. That query ran three times over two
seconds and then reported no denials.

On a loaded macOS CI runner logd stores a kernel sandbox report *seconds*
after the fact. Two of three macOS runs in one day failed
`run::a_successful_run_warns_about_refused_writes` and
`run::a_failed_run_names_the_writes_the_sandbox_refused`, and a rate probe on
the runner measured 1 of 12 repeated runs naming no denial **whose denial the
log does hold**: a later query found it. All three queries had succeeded and
returned other events, so Graft asked correctly and read the answer correctly;
the answer was simply not there yet. `graft run` then reported a refused write
as if nothing had been refused, which is the silent failure an agent cannot
debug.

The tests had their own version of the mistake. When a denial went unnamed
they asked whether the log records denials *in general*, by making a fresh
`sandbox-exec` denial and looking for it. That answers a different question at
a different time: it holds the log to its best moment, not to the run's, so a
log that merely lagged reads as Graft's fault, and a log that dropped the
run's report passes as healthy.

## Options considered

- **A. Wait longer, on a fixed schedule.** Still a guess: any fixed wait is
  wrong on the machine that is slower, and every run that denied nothing pays
  the full wait.
- **B. No wait; report denials only when a later command asks.** Leaves the
  agent without the explanation at the moment it needs it.
- **C. Ask until the log has stored a denial made *after* the run.** That
  denial is the proof of currency: what the log holds for the run is then
  final, so an empty answer can be believed and a found denial returned at
  once. An ordinary run pays only until the probe lands, not a fixed wait.
- **D. Report nothing when the log is unclear.** Silence reads as "nothing was
  refused", which is the false claim this decision exists to stop.

## Decision

C, with a bound and with honest uncertainty.

- After the command exits, `graft run` makes one tagged denial of its own
  (`graft-probe-<session>`, refusing a write to a path that does not exist)
  and asks the log for the run's tag *and* the probe's, retrying with growing
  pauses. A found denial ends the wait; a stored probe ends it with the
  denials found so far.
- The query window is anchored on the run's start (`--last` of the time since
  then, plus a margin), so no retry can slide past the denial it wants.
- A `log show` that fails is retried rather than ending the search: a busy log
  store is exactly when a retry is needed.
- The wait is bounded at 15 s (logd was 11 s late with a runner saturated by
  six busy children), and at 3 s where the probe itself could not be
  made. A run whose log never shows the probe, or never answers, prints that
  the log did not show whether a write was refused, rather than leaving an
  empty list to be read as none. Over MCP the same words fill `sandbox.hint`
  for a run that failed, where an unnameable refusal would explain the
  failure; a successful run keeps `sandbox`'s shape unchanged.
- Denials are matched on the run's tag only: the log holds other processes'
  denials and Graft's own `log show` invocations, which quote the tag in their
  arguments.
- The tests wait up to 20 s for *this run's* denial and fail only when the log
  holds it; a denial the log never stores is skipped with the query and its
  matches printed.

## Consequences

- A refused write is named in the run that refused it, on a runner whose log
  lags by seconds, without a fixed cost for the runs that refused nothing:
  those pay only until the probe lands.
- Every macOS `graft run` now leaves one extra sandbox report in the log.
- A machine whose unified log stops recording denials makes `graft run` say
  so instead of silently reporting nothing; the report says what it knows.
- A denial stored more than 15 s after the run, or out of order with the
  probe's, is still missed: the report says it could not see, not that none
  was refused.
