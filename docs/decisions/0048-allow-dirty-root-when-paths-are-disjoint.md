# 0048: Allow a dirty Root when the paths are disjoint
Status: accepted

## Context

Landing on the branch Root has checked out fast-forwards it (`git merge
--ff-only`, ADR 0017 option H), and Graft refused that whenever Root had
any uncommitted tracked file. Untracked files were already fine: a
fast-forward leaves them alone.

With many threads working one Root, the checked-out branch is shared, so
one thread's uncommitted edit blocked every other thread's landing for as
long as it lived (field report CAPY-1, 2026-12-15: "blocked landings for
hours"). A fast-forward only rewrites the files the landing commit
changes, so a change to any other path is exactly what `git pull
--ff-only` allows, and `git merge --ff-only` itself would have allowed it.

## Options considered

- A. Keep refusing on any uncommitted change. Safe, and the reason the
  report was filed.
- B. Let `git merge --ff-only` decide, with no pre-check. Correct, but a
  refusal then arrives as a raw git error after the merge, gate and commit
  have run, with no Graft error code, and a dry run cannot predict it.
- C. A flag that skips the check entirely. Simple, but it would let a
  landing overwrite another thread's uncommitted work whenever git's own
  overwrite check does not catch it (for instance a path the landing
  changes the same way git considers clean), and it cannot be predicted.
- D. A flag that proceeds only when the dirty paths are provably disjoint
  from the paths the landing writes, and otherwise refuses naming them.

## Decision

D: `graft integrate --allow-dirty`, which requires `--update-checkout`
and only affects the branch Root has checked out.

- Before landing, Root's tracked changes (staged or not) are read with
  `git status --porcelain -z --untracked-files=no --no-renames`, and the
  paths the landing writes with `git diff --name-only -z --no-renames
  <head> <new>` in the scratch checkout (renames appear as a delete and an
  add, so both paths count). Any intersection refuses with
  `root_dirty_overlap`, listing the paths.
- No intersection: the fast-forward runs. Root's uncommitted changes are
  neither discarded, merged, committed nor staged differently; they sit on
  top of the new tree exactly as after `git pull --ff-only`.
- The overlap is checked after the commit is built and before the dry-run
  branch returns, so a `--dry-run` predicts the real landing.
- Untracked files are left out of the blanket refusal (a fast-forward
  leaves them alone) but included in the overlap check: a landing that adds
  a path an untracked file holds would overwrite it, which git refuses too,
  so the refusal lands in Graft's message instead of a raw git error after
  the gate has run. Ignored files stay invisible to both, as git's own check
  treats them.
- Without `--allow-dirty`, the refusal adds a hint naming the flag; with
  it, the refusal code is `root_dirty_overlap` instead of `root_not_clean`.

## Consequences

- A thread can land while another thread has unrelated uncommitted work
  in Root. Overlapping work still stops the landing, before anything moves,
  and says which file to deal with.
- `git merge --ff-only` remains the last line of defence: if Root changes
  between the check and the merge, git refuses rather than overwriting.
- MCP `graft_integrate` takes `allow_dirty`, with the same semantics.
