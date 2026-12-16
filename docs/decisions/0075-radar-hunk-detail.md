# 0075: Hunk detail in radar's overlaps

Status: accepted

## Context

`graft radar` reported that two live grafts changed the same file and named
nothing else about it. Astrix (ASTR-1, 404khai/astrid, macOS APFS) hit that
in a real collision: `path no-orbs + studio-eyes web/src/docs/Docs.tsx`
told them the file, not whether the changes met, so the crew fetched the
sibling branch and read its diff to find out. Line ~247 on one side against
14 and 200–215 on the other: no collision at all.

Radar already reads the changed files of every graft that shares a path, to
name symbols with tree-sitter and to seed the behaviour checks, so both
sides' contents are in memory when it reports the overlap.

## Options considered

1. **Merge every overlapping pair in memory** as `--forecast` does and
   report only conflicts. Exact, but it needs a scratch directory and the
   merge tools for each pair, and it hides the reason: two grafts can touch
   the same function and still merge cleanly.
2. **Name the changed line ranges** each graft rewrites in the file, from
   the diff radar already has.
3. **Name the changed tree-sitter nodes.** Radar has these for free, but
   they only exist for Rust, TypeScript, Python and Go, they answer at
   function granularity, and a 40-line function touched at both ends would
   read as a collision that a line merge resolves.

## Decision

Option 2. Each path and symbol overlap carries, per graft, the base-side
line ranges its change rewrites: the hunks `graft diff` prints (gix
histogram diff), without context lines, so one range is one run of
consecutive changed lines. A range whose `end + 1 == start` inserts between
two lines rather than replacing any.

Two ranges meet when they share a base line; an insertion meets a rewritten
block only when the block covers the lines on both sides of its gap, and
another insertion only when both land in the same gap. Edits to neighbouring
lines are not a collision, which is what a line merge does. A file only one
side has a base version of — added, deleted, or renamed in — meets every
change to it, and two sides that wrote the same bytes are `identical`. A
binary file reports `binary` with no ranges, because lines mean nothing
there.

The verdict is text in the CLI, bounded: three ranges per graft and a count
of the rest (`disjoint: no-orbs 1 (247–248); studio-eyes 2 (14, 201–203)`).
`--diff` prints every range and the hunks themselves in `graft diff`'s
format. `--json` adds `hunks` to each overlap row, per graft: a count, the
ranges, and whether the file is binary, added or deleted. No key the JSON
already had changes, and rows that come from a merge or a test run — which
have no single file — carry no `hunks` key.

## Consequences

Radar answers "do these collide" from its own output: no `[radar] test`, no
`graft trust`, no scratch checkout and no second branch's diff. The cost is
bounded to files two grafts share, which radar already reads.

The ranges are a strong hint, not a merge. Adjacent-hunk rewrites and
structural merges (Mergiraf) can still land where ranges meet, and a
behaviour failure is invisible to lines; `--forecast` and `--check` remain
the answers that prove a conflict.
