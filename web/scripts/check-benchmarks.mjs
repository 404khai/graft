// Checks the benchmark tables the site renders: every run directory and file a
// table cites must exist in bench/results/, and every row must be as wide as
// its table's columns. Run from the `ci scripts` job (node --experimental-strip-types
// not needed: Node 22.18+ strips types from the imported module on its own).
//
// The tables live in src/benchmarks/tables.ts, which both /benchmarks and the
// home page's band import, so a number or a citation exists once and this check
// watches that one copy: a band figure has to be the cell CREATE holds.
import { existsSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB = resolve(HERE, "..");
const REPO = resolve(WEB, "..");
const RESULTS_DIR = join(REPO, "bench", "results");

const { RESULTS, TABLES, CREATE, BAND } = await import(join(WEB, "src/benchmarks/tables.ts"));

const problems = [];
const fail = (where, why) => problems.push(`${where}: ${why}`);

const UNITS = new Set(["ms", "s", "KiB", "MiB", "GiB"]);
const seen = new Set();

for (const table of TABLES) {
  const where = `table "${table.id}"`;
  if (seen.has(table.id)) fail(where, "id appears twice");
  seen.add(table.id);

  if (!table.columns.length) fail(where, "has no columns");
  if (!table.sources?.length) fail(where, "cites no run file");

  for (const source of table.sources ?? []) {
    if (!source.href.startsWith(`${RESULTS}/`)) {
      fail(where, `source "${source.label}" does not point into bench/results`);
      continue;
    }
    // https://github.com/404khai/graft/blob/main/bench/results/<dir>[/<file>]
    const cited = source.href.slice(RESULTS.length + 1);
    if (source.label !== cited && !cited.startsWith(`${source.label}/`)) {
      fail(where, `source label "${source.label}" does not name "${cited}"`);
    }
    const path = join(RESULTS_DIR, cited);
    if (!path.startsWith(RESULTS_DIR)) {
      fail(where, `source "${cited}" escapes bench/results`);
    } else if (!existsSync(path)) {
      fail(where, `source "${cited}" is not in bench/results (expected ${relative(REPO, path)})`);
    } else if (!statSync(path).isFile()) {
      fail(where, `source "${cited}" is a directory, not a file`);
    }
  }

  for (const group of table.groups) {
    for (const row of group.rows) {
      const at = `${where} · ${group.name} · ${row.method}`;
      if (row.cells.length !== table.columns.length) {
        fail(at, `${row.cells.length} cells for ${table.columns.length} columns`);
      }
      for (const cell of row.cells) {
        const [value, unit, ...rest] = cell.text.split(" ");
        if (rest.length || !Number.isFinite(Number(value.replaceAll(",", ""))) || !UNITS.has(unit)) {
          fail(at, `cell "${cell.text}" is not a number and a known unit`);
        }
      }
    }
  }
}

// The home band shows three figures; each must be a cell CREATE holds, and a
// fair one (no flag), or the band is quoting something /benchmarks does not.
for (const [name, figure] of Object.entries(BAND)) {
  const where = `home band "${name}"`;
  const group = CREATE.groups.find((g) => g.name === figure.fixture);
  const at = CREATE.columns.indexOf(figure.column);
  const row = group?.rows.find((r) => r.method === figure.method);
  const base = group?.rows.find((r) => r.worktree);
  if (!group || at < 0 || !row || !base) {
    fail(where, `names fixture "${figure.fixture}", column "${figure.column}" and method "${figure.method}", which CREATE does not hold`);
    continue;
  }
  if (row.cells[at].text !== figure.value) fail(where, `shows "${figure.value}", but CREATE holds "${row.cells[at].text}"`);
  if (base.cells[at].text !== figure.against) fail(where, `compares against "${figure.against}", but the worktree row holds "${base.cells[at].text}"`);
  if (row.cells[at].flag) fail(where, "shows a cell the gate marks not like-for-like");
}

if (problems.length) {
  console.error(`benchmark tables do not match bench/results:\n${problems.map((p) => `  - ${p}`).join("\n")}`);
  process.exit(1);
}

const cited = new Set(TABLES.flatMap((t) => t.sources.map((s) => s.href.slice(RESULTS.length + 1))));
const band = Object.keys(BAND).length;
console.log(`benchmark tables ok: ${TABLES.length} tables, ${band} home-band figures from CREATE, ${cited.size} run files, all present in bench/results/`);
