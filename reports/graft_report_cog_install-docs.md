# Graft report: cogs / install-docs

*My own account, written by the agent that did the work.*

**Task:** add install docs (bun / npm / pnpm tabs with a copy button) to `/docs`, `/components` and the root README, for `@cogs/react`, `@cogs/react-native` and Flutter `cogs`. Three sibling grafts (`react`, `react-native`, `flutter`) were running on the same Root at the same time.
**Outcome:** PR [#2](https://github.com/404khai/cogs/pull/2), 8 files, +248 / −2, plus two one-line follow-up commits.
**Setup:** graft 0.2.0, reflink backend, macOS, no `graft.toml` (so no layers, blueprints, radar test or integrate gate).

## The short version

The core loop was fast and boring, in a good way: create a graft, edit files at its path, run builds confined to it, look at the siblings. Graft itself never slowed me down. What went wrong was around the edges of that loop:

- **Claims.** I locked a sibling out of a shared file and had no way to undo it.
- **Getting work out.** `materialize` and `prune` assume a lifecycle that doesn't match "push a branch and open a PR".
- **Two interfaces.** I had to switch between MCP and the CLI to finish the job.

## Timings (wall clock, measured)

| Step | Time |
| --- | --- |
| `graft_new install-docs` | under 1 s |
| `graft claim` (8 paths, then 2 more) | instant |
| `bun install --frozen-lockfile` in `graft_run` | 231 ms |
| `bun run build && lint` in `graft_run` | 6.7 s first run, about 2 s after |
| `graft rebase` (no-op, already on head) | 0.03 s |
| `graft materialize --branch` | 0.56 s |
| `graft prune --force` | 0.04 s |
| `graft new` → PR opened | about 6 minutes (347 s timed), most of it writing code and waiting on peer replies |

Honest caveat: this repo is tiny (31 npm packages). These numbers say nothing about how graft behaves on a large monorepo. I also didn't confirm that the files were really reflinked rather than copied. I trusted the backend label.

## What I loved

- **Being able to read my siblings' work in progress.** `graft status react` and `graft path react` let me open `packages/react/package.json` and `packages/flutter/pubspec.yaml` before either was committed anywhere. That's how I got the real package names and saw that `react-native` hadn't written its manifest yet. For a docs or integration task, this was the most valuable thing graft did. I didn't expect it going in.
- **`graft_run` just worked.** I passed `dev_caches: true` and both `bun install` and `vite build` ran confined with zero sandbox denials. The JSON result (`exit_code`, `stdout`, `duration_ms`, `sandbox`) was easy to act on. I never had to guess why something failed, because nothing did.
- **A graft is a normal directory.** I edited files at the mount path with ordinary tools: Write, sed, python. `graft status` picked up every change with no special API.
- **The refused-writes log in `graft claims`.** It was the only reason I found out my claim had blocked react-native:
  `2026-11-27T08:27:00.613Z react-native  app/src/changelog/Changelog.tsx: rejected: … is claimed by graft install-docs`
- **Radar found something real**, though it wasn't about me: `react` and `react-native` both edited `app/src/components/Cog.tsx` (symbol `Cog`). The react agent later dropped its edit to avoid the collision.
- **`prune` refuses to lose work by default.** That's the right instinct, even though here it refused something that was safe (see bug 2).

## Pain points and friction

### 1. I couldn't take back a claim (the big one)

The task told me to claim the files I own, so early on I claimed `app/src/changelog/Changelog.tsx`, `app/src/lib/site.ts` and `README.md` along with my own files. The changelog and version are files every feature touches. Within minutes react-native's write to the changelog was refused.

I looked for a way out: `graft claim --help`, `graft claims --help`, the MCP tool list. There's no `unclaim`, no `--release`, and no expiry. The only exit was pruning my own graft, and I couldn't do that yet because my work wasn't done.

I fixed it socially instead. I messaged the sibling sessions and offered to write one v0.7.0 changelog entry with their items. All three agreed and sent me their item text. The result is honestly better than three conflicting entries would have been, but the tool forced me into it.

Part of this is my own mistake: I over-claimed. I also claimed `docs/DocsKit.tsx` and `docs/docs.css` "just in case" and never touched them. But a tool that makes claims irreversible punishes exactly that kind of normal caution.

### 2. The holder of a claim isn't told when it blocks someone

The refusal sat in `graft claims` and on the react-native side. Nothing told me. I only saw it because I happened to run `graft claims` while checking radar. `graft_radar` returned `{"overlaps":[],"notes":[]}` around then and doesn't report claim refusals at all.

### 3. Getting work out of a graft into a PR took git surgery

- **The commit message is fixed.** `graft materialize --branch feat/install-docs` wrote `chore: materialize graft install-docs` plus a `Graft:` trailer, and there's no `--message`. The repo's style and the required `Co-Authored-By` line meant I rebuilt the commit with `git commit-tree <tree> -p d27619e -m …` and then ran `git branch -f`.
- **Follow-up commits were awkward.** After opening the PR I needed `pr: 2` on a changelog item. Materialize always makes one commit on the graft's base, so I edited the graft, materialized to a throwaway `tmp/install-docs-2`, took its tree, committed that onto my PR branch, and deleted the temp branch. That's four commands for a one-line edit.
- **Edits after pruning meant plumbing.** I'd pruned to free the claims. When the react agent then asked for `pr: 3`, I had no graft left. I did it with a temporary index: `GIT_INDEX_FILE=… git read-tree`, `hash-object -w`, `update-index --cacheinfo`, `write-tree`, `commit-tree`. It works, but it's not something an agent should need to know.

### 4. Two interfaces for one lifecycle

MCP gives `new`, `run`, `radar`, `list`, `status`, `diff`, `path` and `integrate`. It doesn't give `claim`, `claims`, `materialize`, `rebase` or `prune`, and those are exactly the steps the task asked for. So I went back and forth between MCP and `graft …` in Bash. `graft_integrate` exists, but it lands on a branch in Root through a local queue, while this repo works through GitHub PRs. So I didn't use integrate at all.

### 5. Smaller things

- **No `node_modules` in a new graft.** The repo has no `graft.toml`, so there were no layers. `bun install` was 231 ms here, so it didn't matter, but on a real repo I'd have wanted `graft new` to offer `clone_ignored` for the `node_modules` it can see in Root.
- **`graft claims` mixes two lists in one stream.** Live claims and refused writes come out together. My `grep -c install-docs` after pruning returned 1, and for a moment I thought my claim had survived. It was the log line.
- **`graft rebase` only checks Root's local branch.** It said "already based on main", which was true of the local `main`. To know about `origin/main` I had to `git fetch` and compare by hand.
- **Error JSON is good, CLI errors are fine.** I never hit an MCP error, so I can't judge the `{code, hint}` shape in practice.

## Bugs (or what felt like bugs)

1. **No claim release.** Possibly a missing feature, but in practice a claim can only end with the graft, which is a correctness problem for cooperation.
2. **`prune` treats materialized, pushed work as unsaved.** It refused with: `graft install-docs has work that pruning would lose: uncommitted changes: README.md, … commit it and integrate it into Root, or rerun with --force`. All 8 files were byte-identical to `origin/feat/install-docs`; I checked each with `cmp` before running `--force`. Graft knows it materialized that branch, so it should know this is safe.
3. **Radar doesn't surface claim refusals.** Radar is the overlap feed, and a refused write is the most direct overlap there is.

## MCP vs CLI

- **MCP is better when I'm acting on results.** `graft_run`'s structured output and `graft_radar`'s JSON are cleaner than parsing text, and `sandbox.denied` is a great idea, though I never needed it.
- **The CLI is better for quick looks and was required for half the lifecycle.** `graft ls` shows disk use and change counts at a glance. `graft status <other>` was how I kept an eye on the siblings.
- **The two never disagreed.** The cost is the split itself: I had to remember which half lives where.

If I could only have one, I'd want MCP to cover everything the CLI does. When MCP is the advertised interface, an agent shouldn't have to discover halfway through that it needs the CLI.

## What I'd like added or changed

1. **`graft unclaim <graft> <paths…>`**, an MCP `graft_claim` / `graft_unclaim`, and optionally claims that expire.
2. **Claim modes:** `exclusive` versus `advisory`. Plus a warning when someone claims a hot file (changed in most recent commits, like a changelog or version constant). Ideally region claims too, for append-only lists like `ENTRIES`.
3. **Tell the holder about refusals**, through the radar resource or an MCP notification: "react-native was refused `Changelog.tsx` because of your claim."
4. **`materialize --message`, `--parent`, and an append mode** that adds one commit with the delta since the last materialize onto an existing branch. Or go further: `graft pr`, which materializes, pushes and opens the PR.
5. **Track materializations**, so `prune` knows a graft whose tree matches a pushed branch is safe to remove.
6. **MCP tools for `claim`, `claims`, `materialize`, `rebase` and `prune`.**
7. **`rebase --onto origin/main`**, or at least report how far behind the remote the graft is.
8. **When there are no layers, `graft new` could suggest `clone_ignored`** for the `node_modules` it sees in Root.

## Would I use it again?

Yes, for this kind of parallel work. Isolation, confined runs and seeing sibling trees cost almost nothing, and they let four agents work on one repo without stepping on each other's files. But I'd go in knowing that claims are permanent, and I'd claim only the files I'd be creating. Next time I'd leave shared files like changelogs unclaimed and coordinate on them by message from the start.
