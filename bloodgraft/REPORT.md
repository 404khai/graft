# Blood port spike: radar symbol scan vs Rust

Measurement only. Branch `bloodgraft`, off `main` at `f50f9c7`. Never merged, no PR.

Machine: Linux x86_64, Ubuntu 24.04, 2 vCPU, 8 GiB RAM (6.6 GiB cap), ext4,
rustc 1.99.0, clang 18.1.3, Blood 0.0.23. All numbers are wall seconds from
`/usr/bin/time` (plus peak RSS in KiB), 3 runs each, warm cache unless noted.

## Verdict

Blood beats the Rust slice on the CPU-bound symbol scan by a wide margin:
**9.2x on radar-10k** (2.84 s -> 0.31 s median) and **8.7x on radar-100k**
(28.46 s -> 3.27 s median). The full `lib.rs` overlap step (`overlaps`, which
also computes each graft's symbol sets for all shared changed files) is
**9.0x** and **10.3x** faster respectively, and uses 15x less memory.

The outputs are byte-identical: for every fixture, both `scan` and `overlaps`
produce the same bytes, and on all 10,000 source files of radar-10k the
`definitions()` map (103,404 definitions: qualified names, full definition
texts, suffixes) is identical to Rust's tree-sitter result.

One caveat defines what this compares: the Blood side is a **Blood-native
byte scanner**, not the tree-sitter runtime (see "Grammar route"). It is the
alternative the brief named, and it is labelled as such.

## Grammar route and why

Chose the Blood-native scanner route for rs/ts/tsx/py/go. The `.bstb` route
could not be taken here:

- Blood ships `pkg/tree_sitter`, a runtime for pre-extracted `.bstb` v2 tables,
  but no tool or source in the repository turns a grammar into `.bstb`. The
  tables used by its own parity tests are not checked in.
- A `.bstb` table contains a lexer DFA (`lex_state_count`, `lex_ascii_run_count`,
  `lex_range_count`), but tree-sitter's `TSLanguage` (ABI 14/15) has no lexer
  tables: its lexer is generated C in `ts_lex`. An extractor would have to
  synthesise a DFA from that C code, on top of serialising the parser tables.
- Blood's runtime supports external scanners only for JavaScript. Rust,
  TypeScript/TSX and Python each have an external scanner (`scanner.c`);
  Go has none. So even with an extractor, four of the five grammars would
  need new external scanners in Blood.

So the Blood port is a hand-written scanner that mirrors `symbols.rs` and
`lib.rs` semantics: same `Lang::of`, same qualified names and separators,
same definition spans, repeated names suffixed `#2`, `#3`, sorted output,
None for unbalanced/unparseable input, innermost-only `changed_symbols`, and
`overlaps` computing symbols only for files both grafts changed.

Limitations of parity: the None-on-parse-error rule is implemented as
delimiter/string balance checks per language, not tree-sitter's error
recovery, so a syntactically invalid file that is still balanced would parse
instead of returning None. Parity is verified on the unit tests ported from
`symbols.rs` and on the generated corpus; it is not proven for arbitrary
source.

## Results

### Symbol scan (`symbols::changed_symbols`, same files on both sides)

Source fixtures `radar-10k` / `radar-100k` have the same file counts as the
bench tree fixtures, with parseable `.rs`/`.ts`/`.tsx`/`.py`/`.go` files; two
grafts each changed all files so every file is scanned. Each run includes
reading both old and new files from disk.

| fixture | tool | runs (s) | median | spread | RSS |
| --- | --- | --- | --- | --- | --- |
| radar-10k | Rust | 2.76, 2.95, 2.84 | 2.84 s | 6.7% | 6.9 MiB |
| radar-10k | Blood | 0.31, 0.35, 0.30 | 0.31 s | 16.1% | 3.4 MiB |
| radar-100k | Rust | 27.61, 28.46, 29.04 | 28.46 s | 5.0% | 8.9 MiB |
| radar-100k | Blood | 3.27, 3.22, 3.32 | 3.27 s | 3.1% | 12.3 MiB |

Speedups: 9.2x (10k), 8.7x (100k). Outputs `cmp`-identical.

Stock bench fixtures (`tree-10k`, `tree-100k`) are plain `.dat` files, so
`Lang::of` returns None and no tree-sitter parse happens: this is the
path-only / no-symbol baseline. Blood does not regress here.

| fixture | tool | runs (s) | warm median | RSS |
| --- | --- | --- | --- | --- |
| tree-10k | Rust | 2.01 (cold), 0.22, 0.21 | 0.22 s | 3.1 MiB |
| tree-10k | Blood | 0.18 (cold), 0.20, 0.20 | 0.20 s | 3.6 MiB |
| tree-100k | Rust | 18.20 (cold), 1.94, 1.98 | 1.98 s | 5.1 MiB |
| tree-100k | Blood | 1.79 (cold), 1.72, 1.77 | 1.77 s | 11.7 MiB |

Outputs `cmp`-identical (every line `path\tNONE`).

### Overlap step (`lib.rs::overlaps`: changed_symbols + level selection)

| fixture | tool | runs (s) | median | spread | RSS |
| --- | --- | --- | --- | --- | --- |
| radar-10k | Rust | 5.51, 5.50, 5.91 | 5.51 s | 7.4% | 75.4 MiB |
| radar-10k | Blood | 0.61, 0.57, 0.68 | 0.61 s | 18.0% | 5.1 MiB |
| radar-100k | Rust | 65.66, 57.10, 60.48 | 60.48 s | 14.2% | 704 MiB |
| radar-100k | Blood | 5.87, 5.72, 7.10 | 5.87 s | 23.5% | 38 MiB |

The Rust harness computes `graft_radar::overlaps` including its `hunks::detail`
(part of `Overlap`), so it is not purely the scan; Blood's `overlaps` covers
the level/symbol part of the slice and emits the same JSON subset. Outputs
`cmp`-identical.

### End-to-end Rust `graft radar` on the fixtures

The CLI also diffs each graft against its base and computes hunks, which the
Blood slice does not replace. These are the baseline numbers asked for.

| fixture | command | runs (s) | median | spread | RSS |
| --- | --- | --- | --- | --- | --- |
| radar-10k | `graft radar` | 7.77, 7.40, 8.96 | 7.77 s | 20.1% | 94 MiB |
| radar-10k | `graft radar --json` | 7.25, 7.91, 7.37 | 7.37 s | 9.0% | 95 MiB |
| radar-100k | `graft radar` | 113.24, 107.08, 106.04 | 107.08 s | 6.7% | 808 MiB |
| radar-100k | `graft radar --json` | 107.00, 107.77, 108.07 | 107.77 s | 1.0% | 806 MiB |
| tree-10k | `graft radar` | 3.96, 3.02, 3.02 | 3.02 s | 31.1% | 778 MiB |
| tree-10k | `graft radar --json` | 3.23, 3.06, 3.14 | 3.14 s | 5.4% | 778 MiB |
| tree-100k | `graft radar` | killed | — | — | — |

`graft radar` on the stock tree-100k fixture with all 100,000 files changed in
both grafts was stopped by the machine's 6.6 GiB memory cap before finishing
(the 777 MiB on tree-10k scales with file size x 2 grafts x old/new; the stock
files are ~671 MiB per graft vs the smaller source fixtures). The stock tree
fixtures are `.dat` files anyway, so the scan there is path-only; the scan
medians above cover both magnitudes.

## What did not work

- **Blood v0.0.19** (the version in the provided recipe) failed to link every
  program on this box: `__blood_heap_allocs: TLS definition ... mismatches
  non-TLS reference in libblood_std-...a`. It persisted after `blood load .`,
  `blood cache prune --max-gb 0`, deleting `.blood/`, and a clean reinstall.
  v0.0.23 installed and ran hello/test fine, so all work used 0.0.23.
- **`.bstb` grammar tables**: no extractor exists in the Blood repo; the
  lexer DFA is not in `TSLanguage`; and 4 of 5 grammars need external
  scanners, only JS is supported in Blood's runtime.
- **tree-100k end-to-end radar**: OOM as above.
- `blood map --sig` against the full Blood checkout without loading its
  store spun for minutes and was killed; the installed `share/skill/std.sig`
  was enough for API lookups.

## Reproduce

```sh
# Toolchain (v0.0.23; see "What did not work" for 0.0.19)
git clone --filter=blob:none https://github.com/anomalyco/blood.git blood
cd blood && sh tools/install/install.sh --version 0.0.23
export PATH="$HOME/.blood/bin:$PATH"

# Blood port and Rust harness
cd /workspace/graft/bloodgraft
blood load . && blood test
blood build bloodgraft.main -o build/bloodgraft
cargo build --release --manifest-path rust-harness/Cargo.toml

# Fixtures
cd /workspace/graft
cargo build --release -p graft-bench -p graft-cli
target/release/graft-bench fixture tree-10k  ~/.capy/work/bloodgraft/fixtures
target/release/graft-bench fixture tree-100k ~/.capy/work/bloodgraft/fixtures
python3 bloodgraft/gen_radar_fixture.py ~/.capy/work/bloodgraft/fixtures/radar-10k 10000
python3 bloodgraft/gen_radar_fixture.py ~/.capy/work/bloodgraft/fixtures/radar-100k 100000

# For each fixture: git init root, two reflink grafts a and b, edit every file
# (edit_graft.py appends one parseable definition per file; stock trees append a
# byte). Then list changed paths and run the measurements:
cd ~/.capy/work/bloodgraft/fixtures/radar-10k
find src -type f | sort > ~/.capy/work/bloodgraft/results/radar-10k.list
/workspace/graft/bloodgraft/measure.sh scan
/workspace/graft/bloodgraft/measure.sh overlaps
/workspace/graft/bloodgraft/measure.sh radar

# Exact-output checks
symbols-harness scan <old> <a> <list> > rust.out; build/bloodgraft scan <old> <a> <list> > blood.out
cmp rust.out blood.out
symbols-harness overlaps <old> <a> <b> <list> > rust.json; build/bloodgraft overlaps <old> <a> <b> <list> > blood.json
cmp rust.json blood.json
symbols-harness defslist <fixture> <list> > rust.defs; build/bloodgraft defslist <fixture> <list> > blood.defs
cmp rust.defs blood.defs   # 103,404 definition lines on radar-10k
```

`measure.sh` prints one CSV row per run (`fixture,tool,run,seconds,rss_kb`);
the raw outputs are in this directory's `bloodgraft` sources, `gen_radar_fixture.py`,
`edit_graft.py` and `rust-harness/` (a standalone Cargo package, not part of
the workspace; it calls the real `graft-radar` symbols functions).
