# 0043: Warn about copy fallback once per Root
Status: accepted
## Context
On a filesystem without reflinks (ext4 cloud sandboxes in the Planx field
report, wave 1) every `graft new` copies the tree and printed the same
`copied N files instead of reflinking them: ext4 does not support reflinks
(... os error 95)` warning. Agents creating many grafts saw it on every
call; it carried no new information after the first, and repeated
warnings train readers to ignore warnings. The fact itself still matters
(grafts use their full size on disk), so it must stay discoverable.
## Options considered
1. A config switch only (`warn` / `quiet`). Simple, but every user on ext4
   has to find and set it, and a quiet default would hide the first
   occurrence too.
2. Warn once per Root, remembering what was reported, with a config
   override. Needs a small piece of per-Root state.
3. Warn only when doctor or init has not noted it. Doctor is read-only
   apart from its probe, and init runs before the first graft, so neither
   knows what `graft new` will actually hit (cross-filesystem homes, a
   layer on another mount).
4. Downgrade to an info line on stdout. Loses the stderr signal for the
   first, informative occurrence.
## Decision
Option 2. `graft new` records the reason it last warned about in
`roots/<root-id>/copy-fallback` and warns again only for a different
reason (the Root or `$GRAFT_HOME` moved to another filesystem, say). The
same gate covers copied layers and `--clone-ignored` directories. The
first warning says it will not repeat and names the setting.
`[fs] copy_warning` in `config.toml` takes `once` (default), `always`
(the old behaviour) or `never`. The counts line (`N files reflinked, M
copied`), `--json` counts (`reflinked`, `copied`, added here for reflink grafts), and `graft doctor` (reflink support, plus a
`copy warn` row with the active setting) report copies regardless.
## Consequences
Format version 19 adds the file and the key; both are additive. Writing
the file is best effort: failing to write it only means warning again.
Two concurrent `graft new` runs may both warn the first time.
