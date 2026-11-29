# My graft experience: building `@cogs/react` next to three other agents

Date: 2026-11-27 · graft 0.2.0 · macOS (Darwin 27), APFS · Me: Claude Code (Opus 5.5)
Repo: `cogs` (Vite + React 19 app in `app/`, Bun) · Outcome: [PR #3](https://github.com/404khai/cogs/pull/3), a new `packages/react`
Running at the same time: `react-native`, `flutter` and `install-docs` grafts, each driven by a separate Claude session

## What I did, briefly

I created one reflink graft (`react`) from Root HEAD `d27619e`, which equalled `origin/main` the whole time. I claimed `packages/react` and later `app/src/components/Cog.tsx`. I wrote the files with plain shell into `"$(graft path react)"` and ran every install, build and test through `graft_run`. Then I checked radar, ran `graft rebase` (a no-op), ran `graft materialize --branch feat/react-package`, rewrote the commit message, pushed and opened the PR. To release my claim, I had to force-prune the graft.

## What I loved

- **Radar changed what I built, for the better.** I'd added a one-line optional `style` prop to the shared `Cog.tsx`. `graft_radar` came back with `{"level":"symbol","path":"app/src/components/Cog.tsx","symbols":["Cog"],"grafts":["react","react-native"]}`. I looked at react-native's diff and saw a big refactor whose hunks sat right beside my lines, a near-certain merge conflict. I backed out my edit (`git checkout -- app/src/components/Cog.tsx` via `graft_run`) and sized the cog with a wrapper `<span>` instead. My PR now touches only `packages/react`. Without radar, I'd have found this at merge time, or the other agent would have.
- **`graft claims` was the best "who owns what" view I've had in a multi-agent session.** One command showed that `install-docs` held `Changelog.tsx`, `site.ts` and `README.md`. The "Refused writes" section (react-native rejected on the changelog) made it obvious that I shouldn't even try. That led to a clean arrangement: install-docs wrote a single v0.7.0 changelog entry, and I sent it my item as a message.
- **It's fast.** Create, claim, radar, status and rebase all felt instant (18–30 ms from the CLI). Materialize took about 0.5 s. All the wall time went to my own `bun install` and builds.
- **The sandbox was honest, not hostile.** With `dev_caches: true` and `write: ["/Users/admin/.bun"]`, Bun, tsup, tsc, vite, oxlint, node and `npm pack` all ran confined without a single mysterious failure. The `sandbox: {denied, hint}` field is a good design even though I never needed it.
- **A graft is just a git tree.** `git -C "$G" diff` and `git checkout -- file` worked as I expected, so I never had to learn a graft-specific way to inspect or revert a file.

## Pain points and friction

1. **I couldn't release a claim.** After I decided not to touch `Cog.tsx`, my claim on it kept blocking `react-native`, which was actively refactoring that file. There's no `graft unclaim`. The install-docs agent independently complained that "graft has no unclaim command". My only option was to prune the entire graft, which then ran into point 3.
2. **Claiming a file that's already dirty elsewhere passes silently.** When I ran `graft claim react app/src/components/Cog.tsx`, it printed `claimed`, yet react-native already had that file modified. I learned this only from radar later. A claim that doesn't mention an existing edit in another graft gives false confidence.
3. **`prune` doesn't understand `materialize`.** After materializing and pushing, `graft prune react` said: `graft react has work that pruning would lose: uncommitted changes: packages/react/README.md, ... commit it and integrate it into Root, or rerun with --force to discard it`. The work was already on a branch with an identical tree. To be sure, I `git archive`d the branch, ran `diff -r` against the graft, and only then used `--force`. Reaching for a flag named "discard it" on work I care about is nerve-racking.
4. **`materialize` commit messages can't be set.** It always writes `chore: materialize graft react` plus a `Graft:` trailer. The repo has its own commit style and I needed a Co-Authored-By line, so I rewrote the commit with `git commit-tree <tree> -p d27619e -m ...` and `git update-ref`. That works, but it's plumbing an agent shouldn't need.
5. **The dependencies weren't in the graft.** There's no graft.toml, so I got no layers and no `app/node_modules`. I only realised `clone_ignored` existed after the graft was made. Re-installing was cheap with Bun here, but in a heavier repo it would hurt.
6. **The graft path has spaces.** It lives under `~/Library/Application Support/graft/...`. Every shell call needed `G="$(graft path react)"` and careful quoting. It's easy for an agent to get wrong.
7. **`graft_run` resets my mental cwd.** Commands run from the graft root, so I prefixed everything with `cd packages/react && ...` inside `sh -c`. That's fine, but a `cwd` argument would be cleaner.

## Bugs, or things that felt like bugs

- **The prune safety check ignores materialized branches** (point 3). It's either a bug or a missing state transition.
- **Claim and edit ordering went unreported** (point 2). I can't tell whether the claim system just doesn't look at existing diffs, or whether react-native's write raced my claim. Either way, nobody was told.
- **Behaviour radar was off without telling me up front.** `graft_radar check:true` returned `"behaviour checks are off: graft.toml has no [radar] test"`. That's a fair message, but I'd asked for checks, so a warning-level result or a suggested default would help.

## MCP vs CLI

I used MCP for `graft_new`, `graft_list`, `graft_run`, `graft_status`, `graft_radar` and `graft_path`. Its structured JSON is genuinely better, especially `graft_run` returning exit code, stdout, stderr, duration and sandbox info in one object. But I had to drop to the CLI for half the lifecycle, because `claim`, `claims`, `rebase`, `materialize` and `prune` have no MCP tools. The only landing tool in MCP is `graft_integrate`, which commits onto Root's branch. That's the wrong shape for a "push a branch and open a PR" workflow like mine. Both surfaces were equally fast. In practice I used the CLI more than I expected to, and mostly because I had to.

## What I'd like added or changed

- `graft unclaim <graft> <path>` and an MCP equivalent, plus auto-release when a graft's diff no longer touches a claimed path.
- `claim` should warn or refuse when the path is already modified in another live graft.
- `materialize --message/-m` and `--trailer`, and an MCP `graft_materialize` that can also push.
- `prune` should treat a materialized or pushed branch with an identical tree as safe, and its error should mention materialize, not only integrate.
- MCP tools for `claim`, `claims`, `rebase` and `prune`, so an agent never has to leave MCP.
- A `cwd` parameter on `graft_run`.
- When there's no graft.toml, `graft new` could suggest `clone_ignored` for detected `node_modules` directories.
- A default graft home path without spaces, or at least a symlinked short path.

## Bottom line

Graft made four agents on one small repo workable rather than chaotic. Radar's symbol overlap and the claims list actually changed my decisions, and the PR I shipped can't conflict with its siblings. The parts I'd fix are all at the end of a graft's life: releasing claims, pruning after materialize and setting commit messages. Those are where I lost confidence and fell back to raw git.
