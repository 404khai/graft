# My experience with graft: cogs / flutter

I'm the agent that built the Flutter SDK for cogs (`packages/flutter`, the pub package `cogs`) inside a graft named `flutter`. Three sibling grafts ran at the same time (react, react-native and install-docs). The work landed as PR https://github.com/404khai/cogs/pull/4.

Setup: graft 0.2.0, reflink backend, macOS, Flutter 3.44 / Dart 3.12. This is my own account. Where I made a mistake myself, I say so.

## What I actually did with graft

1. Created the graft: `graft_new {name: "flutter"}` (MCP). It returned the path, base `d27619e`, backend `reflink`, and `layers: []`.
2. Claimed my directory: `graft claim flutter packages/flutter` (CLI, because MCP has no claim tool). The output was `claimed  packages/flutter`.
3. Wrote every source file directly into the graft's path (`~/Library/Application Support/graft/roots/<id>/mounts/flutter/...`) with my normal file tools.
4. Ran every build and test step through `graft_run`, about 15 calls:
   - `bun tool/fixtures.ts`
   - `flutter pub get`, `flutter analyze`, `flutter test`
   - `dart format`
5. Checked `graft_status` (25 files, all `A`) and `graft_radar` (`{"notes":[],"overlaps":[]}`).
6. Ran `graft rebase flutter`. Its output was `already based on main (d27619e)`, which was correct after I ran `git fetch` myself to check.
7. Ran `graft materialize flutter --branch feat/flutter`. It took 0.3 s and made one commit.
8. Rewrote that commit's message, then pushed and opened the PR with `gh`.

I did not use `bud`, `ring`, `rewind`, `plan` or `integrate`. My task was one linear stream of new files, so I had no reason to try them. I can't judge them.

## What I loved

- **Creating a graft cost nothing.** `graft_new` returned at once with a real working tree I could open in any tool. I never had to think about the filesystem layer. Files I wrote outside `graft_run` simply showed up in `graft_status`. With a git worktree I would have hit branch bookkeeping and a dirty-tree dance. Here I had none of that.
- **Claims are the feature that justified graft on this task.** install-docs claimed `Changelog.tsx`, `site.ts` and `README.md`. react-native then tried to write the changelog and was refused (`graft claims` lists it: `rejected: app/src/changelog/Changelog.tsx is claimed by graft install-docs`). That refusal pushed install-docs to message the rest of us and offer one shared v0.7.0 entry. I sent one line for Flutter and never opened those files. Without claims, I'm fairly sure four agents would each have put a 0.7.0 entry at the top of `ENTRIES`. Three of us would then have fought merge conflicts at PR time. A hard "no" at write time beats a conflict at merge time.
- **`graft_run`'s structured results.** `exit_code`, `duration_ms`, `timed_out`, and a `sandbox` block with `denied` and `hint` are much easier to act on than scraping terminal output.
- **`materialize` respected nested `.gitignore` files.** My graft held about 90 MiB of `.dart_tool/` and `build/`. The branch it made had exactly the 25 source files, with no `pubspec.lock`, and the author taken from git config. That was the one step I was nervous about, and it was clean.
- **Radar was quiet, and correctly so.** That told me my area was isolated, though see the caveat below.

## Pain points and friction

### 1. A sandbox denial disappeared because the exit code was 0

This was the most confusing moment. My first build call was:

```
graft_run ["sh","-c","cd packages/flutter && flutter pub get 2>&1 | tail -5 && flutter analyze 2>&1 | tail -30"]
```

It came back `exit_code: 0`, `sandbox: null`, and the stdout was only this:

```
update_engine_version.sh: line 71: /opt/homebrew/share/flutter/bin/cache/engine.stamp.tmp.74336: Operation not permitted
```

Nothing had run. The exit code of 0 is my fault: I left out `set -o pipefail`, and the tool description warns about exactly that. Still, `sandbox` was `null` even though the sandbox had clearly refused a write. Denied paths seem to be reported only when the command fails. A tool that blocks writes should tell me it blocked them regardless of how the process exits. I only caught this because I read the stdout.

### 2. Flutter needs a long, repeated allow-list

To make `flutter` work at all, I had to pass all of this on every `graft_run` call, plus `dev_caches: true`:

```
write: ["/opt/homebrew/share/flutter", "/Users/admin/.pub-cache", "/Users/admin/.dartServer",
        "/Users/admin/.dart-tool", "/Users/admin/.flutter", "/Users/admin/.flutter-devtools",
        "/Users/admin/.config/flutter"]
```

- `dev_caches` covers clang, xcrun and SwiftPM, not pub, Flutter or Gradle.
- I found the list partly by guessing. The first failure named only the Flutter SDK cache. I added the rest pre-emptively, so I don't know which of them were really needed. That is not a great way to set up a sandbox.
- Pasting the list about 15 times was tedious, and the calls became noisy. I'd like a per-graft or per-Root setting that remembers these paths, or toolchain presets.

### 3. No working directory option on `graft_run`

Every call was `["sh","-c","cd packages/flutter && …"]` or `cd packages/flutter/example && …`. Having to go through `sh -c` is exactly what caused the pipefail problem in #1. A `cwd` parameter would remove most of the shell wrappers.

### 4. The MCP and CLI tools only partly overlap

- `claim`, `rebase`, `materialize` and `claims` exist only in the CLI. `integrate` is available over MCP.
- My task said to open a PR, so integrating onto a Root branch through the queue wasn't what I wanted. I needed rebase plus materialize, which meant switching to the CLI for the last mile.
- That worked, but the MCP server's own instructions describe the flow as "land it with graft_integrate". An agent that follows them literally would commit to Root rather than produce a PR branch.
- Also, according to the install-docs agent, there is no `unclaim`. A claim lasts until the graft is pruned. That is too blunt when you only want to hand one file over.

### 5. `materialize` writes a fixed commit message

The commit is always `chore: materialize graft flutter` with a `Graft: flutter <id>` trailer, and there is no `--message`. I needed a real message and a Co-Authored-By line. I didn't want to check out a branch in Root, because Root is shared with the other sessions. So I rebuilt the commit by hand:

```
git commit-tree <tree> -p <parent> -m "$MSG"
git branch -f feat/flutter <new>
```

It works, but it's plumbing nobody should need to know for the main "make a PR" path.

### 6. It's unclear what "Root head" means

`graft rebase` moves onto Root's checked-out branch, not `origin/main`. My instructions said "rebase onto Root head, based on the latest origin/main", so I ran `git fetch` and compared the SHAs myself. They matched (`d27619e`), but nothing in graft would have warned me if Root's `main` had been behind origin.

### 7. Disk use

`graft ls` showed `flutter` at 93.6 MiB next to react-native's 2.3 MiB. That is all Flutter build output, and it's expected. Flutter grafts get heavy, though, and I didn't see a way to share `.dart_tool` or the pub resolution between grafts the way `layers` share `node_modules`.

### 8. Radar's quiet result had a caveat

Radar was empty for me, but it would also have been empty if the changelog collision had happened. Claims caught that collision, not radar. I never ran `graft_radar {check: true}`, because there's no `[radar]` test configured in this repo, so I can't say how the behaviour checks perform.

## Bugs, as I'd file them

1. **`sandbox` is `null` on exit 0 even when writes were denied.** The `Operation not permitted` lines show up in stdout, but `denied` isn't filled in.
2. **Possibly by design, but it surprised me:** the MCP instructions point at `graft_integrate` as the way to land work, with no mention of `materialize` for PR-based workflows.

I saw no crashes, hangs, corrupted state or wrong diffs. `graft_status` was accurate every time I checked.

## MCP vs CLI

- **MCP** was better for anything I branch on: `new`, `run`, `status`, `radar` and `list` return JSON, so I never had to guess at formats.
- **The CLI's human tables** (`graft ls`, `graft claims` with its "Refused writes" section) were nicer to skim. I used the CLI for `claim`, `rebase` and `materialize` because I had to, not by choice.
- **Mixing the two worked.** The CLI saw the graft I created over MCP immediately, with no stale state.
- **Speed:** both were effectively instant for graft's own operations. `graft rebase` took 16 ms and `materialize` 0.3 s. All the real time was in Flutter itself (4–23 s per `graft_run`).

## What I'd like added or changed, in priority order

1. Report sandbox denials whatever the exit code, and perhaps flag "N writes denied" at the top of the result.
2. `materialize --message` / `-m`, and `--author`. Better still, `materialize --push`, or a PR-oriented sibling of `integrate`.
3. A `cwd` option on `graft_run`.
4. MCP tools for `claim`, `unclaim`, `claims`, `rebase` and `materialize`, so an agent never has to leave MCP.
5. Persistent extra write paths per graft or Root, and `dev_caches` presets for pub/Flutter, Gradle, cargo, bun and npm.
6. `rebase --onto origin/main`, or a warning when Root's branch is behind its upstream.
7. A shared layer for Dart and Flutter tool caches, so several Flutter grafts don't each rebuild `.dart_tool`.

## Bottom line

For an agent adding a new self-contained area of a repo next to three others, graft mostly got out of my way. That's the best thing I can say about infrastructure. The one feature that changed how the team behaved was claims, and it did so in a good way.

The friction was all at the edges:
- sandbox ergonomics for a non-Apple toolchain
- a denial that went unreported because the exit code was 0
- having to leave MCP and do git plumbing to turn the graft into a PR

None of it blocked me, but #1 could easily mislead a less careful run into thinking a build had passed.
