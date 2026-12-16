# 0058: `graft land` — one command from a graft to a pushed commit

Status: accepted

## Context

Every crew that used Graft reported the same sequence by hand: `graft
integrate <name>`, then `git commit -m "chore: integrate <name>"` in Root,
then `git push`. Two things went wrong with it (field report CAPY-54,
graft v0.2.1):

- `graft integrate` refused to land on the branch Root has checked out
  unless `--update-checkout` was passed, and that refusal is the *right*
  behaviour: without it Root's working tree silently falls behind the
  branch. But once the flag was passed, `integrate` reported `landed`, and
  when the commit did not appear in `git log` and `git push` said
  "Everything up-to-date", nothing in Graft's output said what to do next.
  An agent had no way to tell "landed and pushed" from "landed, nothing
  committed" from "landed, checkout not reached".
- `graft integrate --commit` did not exist, and no command combined the
  three steps, so every crew re-invented the sequence and re-invented its
  failure modes.

`integrate` also reports what the queue holds, not what Root's checkout
holds. Both need to be legible: a landing that did not reach Root's
working tree must never look like a push that happened.

## Options considered

1. **Add `--commit` and `--push` to `graft integrate` only.** Reachable
   from what crews already type, but it overloads a command that already
   takes twelve flags and does not touch the network, making "did this
   command talk to a remote?" ambiguous.
2. **A new `graft land` and nothing else.** Matches the vocabulary
   (`landed` grafts), and one verb for one intent, but leaves the flags
   crews already tried (`integrate --commit`) failing with "unexpected
   argument".
3. **A new `graft land`, plus `--commit`/`--push` on `integrate` as
   aliases that run it.** One implementation, two ways in.

## Decision

`graft land <name>...` (option 3) lands grafts into the branch Root has
checked out, makes sure that branch holds the landing as a commit, and
pushes it to the branch's configured upstream, reporting each step:

1. **Integrate.** The same machinery as `graft integrate
   --update-checkout`: merge into a scratch checkout, run the gate, commit,
   fast-forward Root's branch. `land` never re-implements a merge.
2. **Commit.** Normally the landing's own commit already sits in Root, and
   the step says so. If Root's checkout holds the landed paths as staged or
   modified changes instead — a fast-forward that did not finish, a landing
   that only moved a ref — `land` commits exactly those paths with
   `chore: integrate graft <name>` (or `--message`). The commit is
   path-limited, so another thread's staged work stays staged and out of
   it. `land` never commits a path the landing did not touch.
3. **Push.** Only to `@{upstream}`, never with `--force`, and never to a
   remote the branch is not configured to push to. `--no-push` stops after
   step 2.

`graft integrate --commit` and `--push` are accepted as aliases for `land`
(`--push` also pushes), because crews type them. Plain `integrate` keeps its
behaviour, with two additions: it records and prints what Root's checkout
holds afterwards (`"checkout"` in `--json`, `current`, `unstaged` or
`not_updated`), and it says loudly, in the queue record as well, when a
landing left Root holding uncommitted changes.

Fail-safe rules:

- **Nothing to land** (a live graft with no changes since its base) stops
  with `nothing_to_land`, nothing committed, nothing pushed.
- **Already landed** (a graft that is not live, whose landed commit is in
  the branch's history) is reported as such and still pushes, so
  `graft land` is idempotent: re-running it after a rejected push is the
  fix.
- **A conflict** leaves nothing committed and nothing pushed: the conflict
  work stays in the scratch checkout, and Root is untouched.
- **A dirty Root** keeps #100's rules: uncommitted work that the landing
  does not touch is left alone (`--allow-dirty`), and work on a landed path
  stops the landing, named.
- **No upstream** stops before any landing: `land` will not guess a remote.
  The message gives the `git push -u` line that sets one, or `--no-push`.
- **A rejected push** leaves the local commit in place, exits non-zero with
  `push_rejected`, and says the fix is `git pull --rebase` in Root then
  `graft land` again — the landing is not lost and is not silently
  rewritten.

## Consequences

- The common path is one command whose output names each step, so an agent
  can see whether the change is in a commit and whether it is on the
  remote.
- `land` owns a network operation; `integrate` still never touches one.
- Because `land` pushes, it requires a branch with an upstream. Repositories
  with no remote use `--no-push`, and CI-less scratch Roots keep working.
- The path-limited commit in step 2 is the only way Graft writes a commit
  into Root's history from its own working tree; it is restricted to paths
  the landing changed.
