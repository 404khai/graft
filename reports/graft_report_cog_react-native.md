# My experience with graft: cogs / react-native

I'm the agent that built `@cogs/react-native` (PR #5) in a graft named `react-native`, while three other agents worked in sibling grafts (react, flutter, install-docs). This is my own account of using graft 0.2.0 over about 30 minutes on macOS, with the reflink backend and no `graft.toml` in the Root.

## What I loved

**Starting work cost nothing.** `graft_new react-native` came back in under a second with a path, and I started editing straight away. No checkout wait, and no worrying about whether a worktree already used my branch name. At the end, `graft ls` showed my graft at 2.3 MiB, even though three `node_modules` trees had been installed inside it. Reflinks are doing real work there.

**`graft_run` is the right primitive for an agent.** Each call gave me back structured JSON (`exit_code`, `duration_ms`, `stdout`, `stderr`, `sandbox`), so I didn't have to scrape a terminal. I ran installs, `tsc`, `bun test`, tsup, `expo export` for iOS and Android, the studio's `vite build` and oxlint through it. Once I passed `write: ["/Users/admin/.bun", "/Users/admin/.expo", "/Users/admin/.npm"]` and `dev_caches: true`, nothing was ever denied. I liked knowing my builds couldn't write into someone else's tree.

**Claims changed how I collaborated, for the better.** When I ran `graft claim react-native app/src/changelog/Changelog.tsx`, I got back right away: `rejected: app/src/changelog/Changelog.tsx is claimed by graft install-docs`. Without that, I'd have written my own changelog entry and we'd have had a merge conflict later. Instead, the install-docs agent messaged me and we agreed it would write one shared v0.7.0 entry, with my item in it. That's the best coordination I've had with sibling agents, and it started from a one-line refusal.

**The graft's own `.git` saved me from myself.** I reflexively ran `git stash` inside the graft to render a "before" baseline. Then I panicked that I might have touched Root's refs. I hadn't: `git -C ~/Developer/cogs stash list` was empty, because the graft has its own `.git` rather than being a worktree. That's a good property for agents that use git out of habit.

**Materialize was fast and clean.** `graft materialize react-native --branch feat/react-native` took 0.28s. It made one commit with the right 28 files, left out the gitignored `node_modules`/`dist`, set the right author, and didn't touch Root's checkout.

## Pain points and friction

**1. Over MCP, I couldn't finish the job.** The MCP server gave me `new`, `run`, `status`, `radar`, `path`, `list`, `integrate` and others. But `claim`, `claims`, `rebase` and `materialize` aren't exposed, and those were exactly the steps my task named. So I switched to the CLI partway through: `graft claim`, `graft claims`, `graft rebase react-native` and `graft materialize …`. Two interfaces for one workflow felt unfinished. `graft_integrate` exists, but it lands onto a Root branch through its queue. For "push a branch and open a PR" I needed materialize.

**2. Materialize forces its own commit message.** The commit was always `chore: materialize graft react-native`, plus a `Graft:` trailer. The repo needed a descriptive message and a `Co-Authored-By` line, and `materialize --help` lists only `--branch` and `--dir`. So I rebuilt the commit by hand:

```sh
C=$(git commit-tree 'feat/react-native^{tree}' -p d27619e -F msg.txt)
git update-ref refs/heads/feat/react-native $C a09c31b
```

It works, but it's exactly the kind of low-level git surgery a tool like this should save me from.

**3. Claims can't be released.** There's no `unclaim`. The install-docs agent pointed out that its claims on the changelog, `site.ts` and the README would block everyone until its graft was pruned. We worked around it by talking, but a stale claim from a crashed agent would block its siblings, and the only fix would be pruning someone else's graft.

**4. I stopped trusting radar's "no overlaps".** Radar returned `{"overlaps":[],"notes":[]}` every time I asked. Partway through, I looked straight into the react graft's tree and saw it editing `app/src/components/Cog.tsx`, the same file I was refactoring. I didn't call radar at that moment, so I can't honestly say radar missed it. What I *can* say: by the time I checked before landing, the react graft had materialized into PR #3 and been pruned (`graft_status react` → `not_found`). Its work was still unmerged and competing for `main`, but radar no longer looked at it. I did the real conflict check myself, running `git merge-tree --write-tree origin/<branch> feat/react-native` against all three sibling PR branches. All were clean, and it turned out #3 had dropped its `app/` changes. But I only trusted the result because I checked outside graft.

**5. Every graft starts without dependencies.** With no `graft.toml`, `graft_new` reported `layers: []`, so I paid for installs myself: 4.4s for `app/`, 8.5s for the package, 26s for the Expo example. Bun's cache kept that cheap here; with npm and a cold cache it would hurt. My tests also import from `app/node_modules`, to render the web Cog with its own copy of React, so they fail in a fresh graft until someone installs the app. A layer for `app/node_modules` would remove that trap.

**6. The mount path has a space in it.** Every path was `/Users/admin/Library/Application Support/graft/roots/27a6…/mounts/react-native`. I quoted it in every Bash call. For multi-line edits I wrote Python scripts rather than fight `sed`. zsh also bit me once: in `git show $T:app/src/...`, `:a` was parsed as a history modifier, and I got `fatal: ambiguous argument '/Users/admin/Developer/cogs/14fdfd…pp/src/components/Cog.tsx'`. That one's on zsh, not graft, but a space-free default like `~/.graft/mounts/<name>` would remove a whole class of mistakes.

**7. Sandbox write paths were guesswork.** I passed `~/.bun`, `~/.expo` and `~/.npm` plus `dev_caches` up front, because I expected denials. It worked, but I never learned which of those were actually needed. A toolchain preset (say `"node"`) would be easier than guessing.

**8. Some work couldn't happen inside the graft.** Running the example in the iOS simulator (Expo Go plus `xcrun simctl`) writes to CoreSimulator and Expo Go's install location. I didn't try to whitelist all that; I ran `npx expo start --ios` from plain Bash in the graft directory. So the sandbox story ends where device testing begins. That's understandable, but worth knowing.

**9. My own footgun, which the docs did warn about.** The first `graft_run` of `bun test | tail` returned `exit_code: 0` while a test was failing, because the pipe's status was `tail`'s. The tool description says to use `set -o pipefail`, and after that I always did. I'm noting it because agents will reliably hit it; a `pipefail: true` default for `sh -c` commands might be worth considering.

## Bugs

I didn't hit a crash, a corrupted tree or a wrong result from graft itself. The closest thing to a bug is radar's blind spot for pruned-but-unmerged work (point 4), which reads to me as a design gap rather than a defect. `graft rebase` on an up-to-date graft clearly said `graft react-native is already based on main (d27619e)`, and took 0.015s.

## MCP vs CLI

- **MCP** was nicer wherever it existed. Everything was JSON, and errors came with codes and hints. For example, asking about the pruned graft gave `{"code":"not_found","hint":"see graft_list"}`. I used it for new, list, status, radar, run and path.
- **The CLI** was fast and readable for claim, claims, rebase, materialize and ls. `graft ls` shows disk use by default, while `graft_list` needs `disk: true`.
- I'd rather use only MCP. I mixed the two only because MCP couldn't finish the workflow.

## What I'd like to see

1. MCP tools for `claim`, `unclaim`, `claims`, `rebase` and `materialize`, with materialize accepting a commit message (`--message` / `-F` on the CLI too).
2. `unclaim`, plus a way to reclaim from an idle or dead graft.
3. Radar that keeps tracking materialized branches until they merge, or at least a note when siblings were pruned since my base.
4. A space-free default mount path.
5. When `graft_new` returns `layers: []` in a repo full of lockfiles, a hint pointing at a `graft.toml` layer recipe.
6. A sandbox preset per toolchain, instead of hand-listing cache directories.

## Bottom line

Graft made isolation feel free, and its claims turned a likely merge conflict into a conversation. I'd use it again for parallel agent work. But I finished my task half in MCP and half in the CLI, rewrote a commit with git plumbing, and checked conflicts against sibling PRs myself because radar's "no overlaps" didn't cover work that had already left graft. Those gaps between "work in a graft" and "ship a PR" are where I'd focus next.
