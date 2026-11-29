# 0042: Materialize for pull requests
Status: accepted
## Context
Field reports (`reports/graft_report_cog_react.md`,
`graft_report_cog_install-docs.md`, `graft_report_cog_flutter.md`) show
agents shipping a graft as a pull request rather than through
`graft integrate`. `graft materialize --branch` wrote one commit with a
fixed message, so agents rewrote it by hand, could not add to a branch
that already had a PR, and pushed it themselves. `graft prune` then
refused the graft, because Root's branch never received the work, and
its hint only suggested `integrate` or `--force`.
## Options considered
1. Record each materialize in the database and let prune trust it.
   Needs a schema change, and the record goes stale as soon as the graft
   is edited again or the branch is rewritten.
2. Compare files: prune computes the git tree of the graft's files and
   accepts the graft when some branch (local, remote-tracking, or one the
   graft pushed) has a commit with exactly that tree.
3. Leave prune alone and document `--force` for the PR workflow.
## Decision
Option 2. `graft materialize --branch` takes `-m`/`-F` (repeatable
paragraphs, or a file, `-` for stdin), `--trailer` (repeatable),
`--no-graft-trailer`, `--author`, `--parent REV` (build on a chosen
commit) or `--append` (add a commit on the existing branch), and
`--push [REMOTE]` (default `origin`). `--append` refuses when the branch
does not contain the graft's base, or when the branch has changes since
the graft last put its files there (its newest commit with the graft's
trailer, else the base) that the graft's files do not hold, found with a
three-way `git merge-tree`, since the new commit would undo them
(`--parent <branch>` builds on the branch as it is, once the graft has
them); it adds nothing when the branch already has the graft's files. Prune keeps its existing checks and, only when work would otherwise
be lost, searches every local and
remote-tracking branch for the graft's tree; it reports the branch it
matched (`saved_on` in JSON). A graft whose staged contents differ from
its files, or with commits on other branches that only it has, is still
refused: a branch with its files does not hold that work. The refusal hint names materialize, push
and `--append`.
## Consequences
No on-disk format change. A graft edited after it was pushed no longer
matches and is refused again, which is correct. A remote-tracking branch is trusted as
the record of the last push or fetch, as `git branch -d` trusts an
upstream; prune does not ask the remote. Matching is by the whole
tree, so a branch carrying other commits on top still needs `--append`
(or `--force`). Scanning refs costs one tree build and one `git
for-each-ref` per refused prune, not per prune.
