# 0073: Warn when a graft's base is not the default branch

Status: accepted

## Context

`graft new` bases a graft on Root's HEAD unless it is given `--from`. Root
is a normal checkout, so HEAD is whatever branch the person or agent last
worked on -- often a feature branch. Pull requests, however, target the
repository's default branch.

Astrix (ASTR-1) hit this on a real repository: Root sat on
`feat/weaver-interactions` while pull requests targeted `main`, so every
graft was cut from a stale feature branch. Nothing said so, and the
mistake surfaced only when a pull request carried the wrong commits or
left out everything `main` had gained since. Their workaround was to pass
`--from origin/main` on every call and to brief every agent thread to do
the same -- a standing instruction nothing in the tool enforced.

The information needed to say this is in the repository: git records the
default branch as `refs/remotes/<remote>/HEAD` (set by `git clone` and by
`git remote set-head`), and the distance between two commits is an
ordinary history walk.

## Options considered

- **Change the default base to the default branch.** Rejected. A graft is
  a snapshot of a commit, and agents that pass no flags rely on "the code I
  am looking at" being their base. Silently switching to a branch that was
  last fetched some time ago would make finished work land against a
  different tree than the one it was written and tested on. Reproducibility
  matters more here than a convenient default.
- **Refuse to create a graft from a non-default branch.** Too strong: a
  stacked feature branch is a legitimate base, and the work is often
  exactly what the next pull request should contain.
- **Warn, and let it be configured.** Chosen. The warning names the ref
  the graft was actually cut from and how far it is from the default
  branch, so the agent can act on the measurement instead of a rule.
- **Remember only the base commit (as today).** Rejected: a commit id says
  nothing about which ref it came from, and `graft ls` could not explain a
  graft's origin or compare it with the default branch.

## Decision

`graft new` resolves its base from `--from`, then `new.from` in
`config.toml`, then Root's HEAD. When the base came from Root's HEAD and
it is not the default branch's tip, `graft new` prints one warning naming
Root's branch (or that HEAD is detached), the base commit, the direction
and distance to the default branch, and the two ways to ask for another
base: `--from <default>` on the next call, or `new.from` once.

The default branch is, in order: the branch `refs/remotes/<remote>/HEAD`
names (`origin` first), then `<remote>/main` or `<remote>/master`, then a
local `main` or `master`. When none exists -- a repository with no remote
and no `main` -- nothing is claimed about a default branch. A base asked
for explicitly (`--from` or `new.from`) is never warned about: it is a
deliberate choice, and changing it silently is exactly what this record
avoids.

The ref is recorded with the graft (`grafts.base_ref`, schema v12), so
`graft ls --json` reports `base_ref` and a `default_branch` object
(`{name, behind, ahead}`) for every graft, including ones created before
this version: a stale base is now visible without re-running anything. A
rebase or reopen moves the base to a new commit and drops the recorded
ref, because it no longer names that commit.

Behind and ahead are counted against the newest published commit in the
graft's ancestry (the `base` `graft ls` already shows), so a graft that
was rebased onto the default branch is not reported as stale.

## Consequences

- A graft's origin is a recorded fact, and the staleness of every graft
  is one `graft ls --json` away, which is what an agent needs to notice a
  bad base before it opens a pull request.
- `graft new` costs one extra history walk per call: bounded by the
  commits the base and the default branch do not share.
- `graft ls --json` gains two fields and a per-graft history walk, in the
  same order as the status it already computes.
- `graft new` in a repository with no remote says nothing about a default
  branch. A user in that shape who wants the warning needs a local `main`
  or `master`, which is also what the fallback compares against.
- The on-disk format moves to 23 (schema v12). Older binaries ignore the
  column; grafts created before it simply have no recorded ref.
