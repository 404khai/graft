import { Icon } from "./Icon";

/**
 * Grafts vs worktrees, from the committed runs in bench/results/. Every value
 * is a median a result file holds, and each table names the files it reads.
 * Cells the bench gate marks not like-for-like carry a flag and are never
 * highlighted; see 404khai/graft#138.
 */
type Cell = { text: string; flag?: "†" | "‡"; muted?: boolean };
type Row = { method: string; worktree?: boolean; cells: Cell[] };
type Group = { name: string; files: string; rows: Row[] };
type Table = {
  id: string;
  title: string;
  columns: string[];
  groups: Group[];
  highlight?: boolean;
  /** "column" compares methods down a fixture; "row" compares methods across a workload. */
  compare?: "column" | "row";
  wide?: boolean;
  foot?: { flag: string; text: string }[];
  sources: { label: string; href: string }[];
};

const GH = "https://github.com/404khai/graft/blob/main/bench/results";
const XFS = `${GH}/linux-x86_64-xfs-2026-12-16/summary.md`;
const XFS_LARGE = `${GH}/linux-x86_64-xfs-2026-12-15-large/summary.md`;
const EXT4 = `${GH}/linux-x86_64-ext4-2026-12-16/summary.md`;
const LANDING = `${GH}/linux-x86_64-xfs-2026-12-16-landing-interleaved/landing.md`;
const WRITES = `${GH}/linux-x86_64-xfs-2026-12-16-fuse-writes/ab.md`;

const XFS_FOOT = { flag: "†", text: "graft new builds the fixture's shared dependency layer on its first graft, so on the Node fixture the graft's create and memory include an install that git worktree add does not do. Read Ready instead; the bench gate marks these cells not like-for-like." };
const WRITE_FOOT = { flag: "‡", text: "10,000 small writes in a virtual graft after #139: 5.46 s median, five alternating rounds. The matrix measured 10.71 s before that change." };

const CREATE: Table = {
  id: "create",
  title: "Create, start and remove",
  columns: ["Create", "Ready, later agents", "Disk per agent", "Memory, create", "Prune"],
  highlight: true,
  wide: true,
  foot: [XFS_FOOT],
  sources: [
    { label: "linux-x86_64-xfs-2026-12-16", href: XFS },
    { label: "linux-x86_64-xfs-2026-12-15-large", href: XFS_LARGE },
  ],
  groups: [
    {
      name: "small",
      files: "1,008 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "115 ms" }, { text: "674 ms" }, { text: "7.6 MiB" }, { text: "5.4 MiB" }, { text: "72 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "69 ms", flag: "†" }, { text: "236 ms" }, { text: "672 KiB" }, { text: "104.7 MiB", flag: "†" }, { text: "59 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "38 ms", flag: "†" }, { text: "209 ms" }, { text: "148.5 KiB" }, { text: "104.3 MiB", flag: "†" }, { text: "15 ms" }] },
      ],
    },
    {
      name: "rust",
      files: "244 files · cargo test · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "41 ms" }, { text: "1.91 s" }, { text: "200.7 MiB" }, { text: "5.4 MiB" }, { text: "109 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "38 ms" }, { text: "1.83 s" }, { text: "199.8 MiB" }, { text: "14.1 MiB" }, { text: "91 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "38 ms" }, { text: "4.02 s" }, { text: "201.4 MiB" }, { text: "12.5 MiB" }, { text: "106 ms" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "761 ms" }, { text: "760 ms" }, { text: "84.9 MiB" }, { text: "46.4 MiB" }, { text: "547 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "280 ms" }, { text: "277 ms" }, { text: "6.0 MiB" }, { text: "23.0 MiB" }, { text: "443 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "36 ms" }, { text: "37 ms" }, { text: "44.5 KiB" }, { text: "12.8 MiB" }, { text: "38 ms" }] },
      ],
    },
    {
      name: "mixed",
      files: "10,009 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "833 ms" }, { text: "834 ms" }, { text: "148.9 MiB" }, { text: "118.0 MiB" }, { text: "568 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "287 ms" }, { text: "287 ms" }, { text: "6.0 MiB" }, { text: "23.2 MiB" }, { text: "442 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "41 ms" }, { text: "44 ms" }, { text: "44.5 KiB" }, { text: "12.8 MiB" }, { text: "44 ms" }] },
      ],
    },
    {
      name: "deep",
      files: "10,001 files, 40 deep · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "871 ms" }, { text: "874 ms" }, { text: "86.5 MiB" }, { text: "47.9 MiB" }, { text: "645 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "388 ms" }, { text: "392 ms" }, { text: "7.6 MiB" }, { text: "33.6 MiB" }, { text: "461 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "40 ms" }, { text: "42 ms" }, { text: "44.5 KiB" }, { text: "12.7 MiB" }, { text: "44 ms" }] },
      ],
    },
    {
      name: "tree-100k",
      files: "100,001 files · 1 agent",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "7.24 s" }, { text: "7.24 s" }, { text: "850.6 MiB" }, { text: "415.1 MiB" }, { text: "5.28 s" }] },
        { method: "graft (reflink)", cells: [{ text: "4.20 s" }, { text: "4.21 s" }, { text: "61.5 MiB" }, { text: "90.5 MiB" }, { text: "4.34 s" }] },
        { method: "graft (FUSE)", cells: [{ text: "53 ms" }, { text: "57 ms" }, { text: "60.0 KiB" }, { text: "12.7 MiB" }, { text: "284 ms" }] },
      ],
    },
  ],
};

const EXT4_TABLE: Table = {
  id: "ext4",
  title: "Without reflinks (ext4)",
  columns: ["Create", "Ready, later agents", "Disk per agent"],
  highlight: true,
  foot: [XFS_FOOT],
  sources: [{ label: "linux-x86_64-ext4-2026-12-16", href: EXT4 }],
  groups: [
    {
      name: "small",
      files: "1,008 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "117 ms" }, { text: "656 ms" }, { text: "7.3 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "64 ms", flag: "†" }, { text: "211 ms" }, { text: "7.4 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "42 ms", flag: "†" }, { text: "221 ms" }, { text: "167.0 KiB" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "735 ms" }, { text: "731 ms" }, { text: "80.2 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "186 ms" }, { text: "184 ms" }, { text: "80.2 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "42 ms" }, { text: "42 ms" }, { text: "48.0 KiB" }] },
      ],
    },
    {
      name: "mixed",
      files: "10,009 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "860 ms" }, { text: "848 ms" }, { text: "144.2 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "191 ms" }, { text: "186 ms" }, { text: "144.2 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "41 ms" }, { text: "44 ms" }, { text: "48.0 KiB" }] },
      ],
    },
  ],
};

const LANDING_TABLE: Table = {
  id: "landing",
  title: "Getting the change into history",
  columns: ["graft", "git worktree"],
  highlight: false,
  foot: [
    { flag: "◆", text: "Not like-for-like. graft's side is a whole integrate: it checks the change out into a landing bay, merges it structurally, runs the test gate, commits and pushes. git's side is one git merge --no-ff plus the same gate. Read this row as what a landing costs, not as a head-to-head." },
  ],
  sources: [{ label: "linux-x86_64-xfs-2026-12-16-landing-interleaved", href: LANDING }],
  groups: [
    {
      name: "small",
      files: "1,008 files",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "111 ms" }, { text: "175 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "923 ms" }, { text: "347 ms" }] },
      ],
    },
    {
      name: "rust",
      files: "244 files · cargo test as the gate",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "102 ms" }, { text: "156 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "2.21 s" }, { text: "1.83 s" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "272 ms" }, { text: "552 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "1.17 s" }, { text: "411 ms" }] },
      ],
    },
  ],
};

const WORKSPACE: Table = {
  id: "workspace",
  title: "Inside the workspace",
  columns: ["graft (reflink)", "graft (FUSE)", "git worktree"],
  highlight: true,
  compare: "row",
  foot: [WRITE_FOOT],
  sources: [
    { label: "linux-x86_64-xfs-2026-12-16", href: `${GH}/linux-x86_64-xfs-2026-12-16/workloads.md` },
    { label: "fuse-writes/ab.md", href: WRITES },
  ],
  groups: [
    {
      name: "tree-10k",
      files: "10,001 files",
      rows: [
        { method: "write one 1 GiB file", cells: [{ text: "1.43 s" }, { text: "3.87 s" }, { text: "2.24 s", muted: true }] },
        { method: "write 10,000 small files", cells: [{ text: "269 ms" }, { text: "5.46 s", flag: "‡" }, { text: "254 ms", muted: true }] },
        { method: "ripgrep", cells: [{ text: "38 ms" }, { text: "150 ms" }, { text: "41 ms", muted: true }] },
        { method: "find", cells: [{ text: "6 ms" }, { text: "24 ms" }, { text: "6 ms", muted: true }] },
        { method: "git status", cells: [{ text: "34 ms" }, { text: "46 ms" }, { text: "41 ms", muted: true }] },
      ],
    },
    {
      name: "rust",
      files: "244 files",
      rows: [
        { method: "cold cargo build", cells: [{ text: "467 ms" }, { text: "1.24 s" }, { text: "484 ms", muted: true }] },
        { method: "cargo test", cells: [{ text: "791 ms" }, { text: "1.03 s" }, { text: "827 ms", muted: true }] },
      ],
    },
  ],
};

const TABLES = [CREATE, EXT4_TABLE, LANDING_TABLE, WORKSPACE];

const UNITS: Record<string, number> = { ms: 1, s: 1000, KiB: 1, MiB: 1024, GiB: 1024 * 1024 };

function num(v: string) {
  const [n, u] = v.split(" ");
  const value = Number(n.replaceAll(",", ""));
  return Number.isFinite(value) && UNITS[u] ? value * UNITS[u] : null;
}

/** Best in a column or a row, only when it is at least 20% clear of the next; ties stay plain. */
function bestIndex(rows: Row[], column: number) {
  const values = rows
    .map((r, i) => ({ i, v: r.cells[column].flag ? null : num(r.cells[column].text) }))
    .filter((x): x is { i: number; v: number } => x.v !== null)
    .sort((a, b) => a.v - b.v);
  if (values.length < 2) return null;
  return values[0].v * 1.2 <= values[1].v ? values[0].i : null;
}

function bestInRow(row: Row) {
  const values = row.cells
    .map((c, i) => ({ i, v: c.flag ? null : num(c.text) }))
    .filter((x): x is { i: number; v: number } => x.v !== null)
    .sort((a, b) => a.v - b.v);
  if (values.length < 2) return null;
  return values[0].v * 1.2 <= values[1].v ? values[0].i : null;
}

function BenchTable({ table }: { table: Table }) {
  return (
    <div className="compare-block">
      <h3 className="compare-title">{table.title}</h3>
      <div className="compare-scroll">
        <table className={`compare-table${table.wide ? " is-wide" : ""}`}>
          <thead>
            <tr>
              <th scope="col">Fixture</th>
              <th scope="col">Method</th>
              {table.columns.map((c) => (
                <th key={c} scope="col">{c}</th>
              ))}
            </tr>
          </thead>
          {table.groups.map((g) => {
            const best = table.highlight
              ? table.columns.map((_, c) => bestIndex(g.rows, c))
              : table.columns.map(() => null);
            const rowBest = table.highlight && table.compare === "row";
            return (
              <tbody key={g.name}>
                {g.rows.map((r, i) => (
                  <tr key={r.method} className={r.worktree ? "is-worktree" : undefined}>
                    {i === 0 && (
                      <th scope="rowgroup" rowSpan={g.rows.length} className="compare-fixture">
                        <b>{g.name}</b>
                        <span>{g.files}</span>
                      </th>
                    )}
                    <td className="compare-method">{r.method}</td>
                    {r.cells.map((c, ci) => (
                      <td
                        key={table.columns[ci]}
                        className={[
                          (rowBest ? bestInRow(r) === ci : best[ci] === i) ? "is-best" : "",
                          c.muted ? "is-muted" : "",
                        ].filter(Boolean).join(" ") || undefined}
                      >
                        {c.text}
                        {c.flag && <sup>{c.flag}</sup>}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            );
          })}
        </table>
      </div>
      {table.foot && (
        <ul className="compare-foot">
          {table.foot.map((f) => (
            <li key={f.flag}>
              <sup>{f.flag}</sup> {f.text}
            </li>
          ))}
        </ul>
      )}
      <p className="compare-source">
        From{" "}
        {table.sources.map((s, i) => (
          <span key={s.href}>
            <a href={s.href}>{s.label}</a>
            {i < table.sources.length - 1 ? ", " : ""}
          </span>
        ))}
        .
      </p>
    </div>
  );
}

export function Compare() {
  return (
    <section className="compare" id="compare">
      <div className="section-head">
        <div>
          <span className="eyebrow">[02] Grafts vs worktrees</span>
          <h2>Measured, not promised.</h2>
        </div>
        <p>
          Four agents per fixture, each creating a workspace one after another on a 4-vCPU cloud
          VM with a dedicated XFS volume (reflinks), then a command that shows the workspace is
          usable. Medians over two runs; every spread is in the run directory each table links.
        </p>
      </div>

      {TABLES.map((t) => (
        <BenchTable key={t.id} table={t} />
      ))}

      <div className="compare-notes">
        <p>
          <b>Where grafts lose.</b> The lazy backend wins on creation and pays a read tax for it:
          inside a FUSE graft the first agent is ready in 4.08 s against 1.91 s, a cold{" "}
          <code>cargo build</code> takes 1.24 s against 484 ms, <code>find</code> and{" "}
          <code>rg</code> are 3–4× a worktree's, and 10,000 small writes cost about 20×. On ext4, where a graft copies
          instead of reflinking, it creates faster and its disk matches a worktree's. Landing onto{" "}
          <code>main</code> is a whole integrate against a single <code>git merge</code>, so the
          table labels it rather than scoring it. The rows and their spreads come from the run
          directories named above; nothing here is estimated.
        </p>
        <a href="https://github.com/404khai/graft/tree/main/bench/results">
          Every table, gate and spread <Icon name="arrow-right" size={14} />
        </a>
      </div>

      <p className="compare-source compare-method-note">
        The runs record <code>graft 0.2.1</code> in their headers: they were taken on <code>main</code>{" "}
        during the 0.3.0 work, before the version was bumped for release. Reproduce any row with{" "}
        <a href="https://github.com/404khai/graft/blob/main/bench/run.sh">bench/run.sh</a>; the
        method is in <a href="https://github.com/404khai/graft/blob/main/bench/README.md">bench/README.md</a>.
      </p>
    </section>
  );
}
