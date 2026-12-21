/**
 * Grafts vs worktrees, from the committed runs in bench/results/. Every value
 * is a median a result file holds, and each table names the files it reads.
 * Cells the bench gate marks not like-for-like carry a flag and are never
 * highlighted; see 404khai/graft#138.
 *
 * The /benchmarks page shows all of TABLES and the home band (components/
 * BenchBand.tsx) reads its three headline numbers out of CREATE through BAND,
 * so a number exists here once. scripts/check-benchmarks.mjs reads this module
 * and fails when a cited run directory or file is not in bench/results/, or
 * when a band figure is not a cell of CREATE.
 */
export type Cell = { text: string; flag?: "†"; muted?: boolean };
export type Row = { method: string; worktree?: boolean; cells: Cell[] };
export type Group = { name: string; files: string; rows: Row[] };
export type Table = {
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

export const RESULTS = "https://github.com/404khai/graft/blob/main/bench/results";

/** A file inside a run directory, with the run it came from as its label. */
const run = (dir: string, file: string) => ({ label: `${dir}/${file}`, href: `${RESULTS}/${dir}/${file}` });
/** A whole run directory: links its summary, the file every table reads first. */
const summary = (dir: string) => ({ label: dir, href: `${RESULTS}/${dir}/summary.md` });

const XFS_RUN = "linux-x86_64-xfs-2026-12-16";
const XFS_LARGE_RUN = "linux-x86_64-xfs-2026-12-16-large";
const EXT4_RUN = "linux-x86_64-ext4-2026-12-16";

const XFS_FOOT = { flag: "†", text: "graft new builds the fixture's shared dependency layer on its first graft, so on the Node fixture the graft's create and memory include an install that git worktree add does not do. Read Ready instead; the bench gate marks these cells not like-for-like." };

export const CREATE: Table = {
  id: "create",
  title: "Create, start and remove",
  columns: ["Create", "Ready, later agents", "Disk per agent", "Memory, create", "Prune"],
  highlight: true,
  wide: true,
  foot: [XFS_FOOT],
  sources: [summary(XFS_RUN), summary(XFS_LARGE_RUN)],
  groups: [
    {
      name: "small",
      files: "1,008 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "120 ms" }, { text: "658 ms" }, { text: "7.6 MiB" }, { text: "5.5 MiB" }, { text: "84 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "76 ms", flag: "†" }, { text: "253 ms" }, { text: "648 KiB" }, { text: "102.9 MiB", flag: "†" }, { text: "63 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "38 ms", flag: "†" }, { text: "214 ms" }, { text: "188 KiB" }, { text: "103.0 MiB", flag: "†" }, { text: "15 ms" }] },
      ],
    },
    {
      name: "rust",
      files: "244 files · cargo test · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "46 ms" }, { text: "1.82 s" }, { text: "200.6 MiB" }, { text: "5.5 MiB" }, { text: "121 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "38 ms" }, { text: "1.86 s" }, { text: "199.8 MiB" }, { text: "13.7 MiB" }, { text: "114 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "39 ms" }, { text: "3.35 s" }, { text: "200.6 MiB" }, { text: "12.6 MiB" }, { text: "103 ms" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "764 ms" }, { text: "765 ms" }, { text: "84.9 MiB" }, { text: "46.3 MiB" }, { text: "546 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "262 ms" }, { text: "259 ms" }, { text: "6.0 MiB" }, { text: "18.7 MiB" }, { text: "462 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "45 ms" }, { text: "43 ms" }, { text: "44 KiB" }, { text: "12.9 MiB" }, { text: "39 ms" }] },
      ],
    },
    {
      name: "mixed",
      files: "10,009 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "814 ms" }, { text: "815 ms" }, { text: "148.9 MiB" }, { text: "118.0 MiB" }, { text: "552 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "266 ms" }, { text: "262 ms" }, { text: "6.0 MiB" }, { text: "18.9 MiB" }, { text: "445 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "41 ms" }, { text: "44 ms" }, { text: "44 KiB" }, { text: "12.9 MiB" }, { text: "42 ms" }] },
      ],
    },
    {
      name: "deep",
      files: "10,001 files, 40 deep · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "860 ms" }, { text: "874 ms" }, { text: "86.5 MiB" }, { text: "48.0 MiB" }, { text: "644 ms" }] },
        { method: "graft (reflink)", cells: [{ text: "327 ms" }, { text: "324 ms" }, { text: "7.6 MiB" }, { text: "23.9 MiB" }, { text: "466 ms" }] },
        { method: "graft (FUSE)", cells: [{ text: "48 ms" }, { text: "45 ms" }, { text: "44 KiB" }, { text: "12.8 MiB" }, { text: "48 ms" }] },
      ],
    },
    {
      name: "tree-100k",
      files: "100,001 files · 1 agent",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "7.36 s" }, { text: "7.36 s" }, { text: "850.7 MiB" }, { text: "415.1 MiB" }, { text: "5.37 s" }] },
        { method: "graft (reflink)", cells: [{ text: "2.37 s" }, { text: "2.37 s" }, { text: "61.6 MiB" }, { text: "65.0 MiB" }, { text: "4.70 s" }] },
        { method: "graft (FUSE)", cells: [{ text: "50 ms" }, { text: "55 ms" }, { text: "64.0 KiB" }, { text: "13.1 MiB" }, { text: "317 ms" }] },
      ],
    },
  ],
};

export const EXT4_TABLE: Table = {
  id: "ext4",
  title: "Without reflinks (ext4)",
  columns: ["Create", "Ready, later agents", "Disk per agent"],
  highlight: true,
  foot: [XFS_FOOT],
  sources: [summary(EXT4_RUN)],
  groups: [
    {
      name: "small",
      files: "1,008 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "140 ms" }, { text: "712 ms" }, { text: "7.3 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "55 ms", flag: "†" }, { text: "235 ms" }, { text: "7.4 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "47 ms", flag: "†" }, { text: "238 ms" }, { text: "171 KiB" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "770 ms" }, { text: "759 ms" }, { text: "80.2 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "177 ms" }, { text: "166 ms" }, { text: "80.2 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "45 ms" }, { text: "46 ms" }, { text: "52 KiB" }] },
      ],
    },
    {
      name: "mixed",
      files: "10,009 files · 4 agents",
      rows: [
        { method: "git worktree", worktree: true, cells: [{ text: "882 ms" }, { text: "872 ms" }, { text: "144.2 MiB" }] },
        { method: "graft (copy)", cells: [{ text: "183 ms" }, { text: "177 ms" }, { text: "144.2 MiB" }] },
        { method: "graft (FUSE)", cells: [{ text: "44 ms" }, { text: "42 ms" }, { text: "52 KiB" }] },
      ],
    },
  ],
};

export const LANDING_TABLE: Table = {
  id: "landing",
  title: "Getting the change into history",
  columns: ["graft", "git worktree"],
  highlight: false,
  foot: [
    { flag: "◆", text: "Not like-for-like. graft's side is a whole integrate: it checks the change out into a landing bay, merges it structurally, runs the test gate, commits and pushes. git's side is one git merge --no-ff plus the same gate. Read this row as what a landing costs, not as a head-to-head." },
  ],
  sources: [run(XFS_RUN, "landing.md")],
  groups: [
    {
      name: "small",
      files: "1,008 files",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "100 ms" }, { text: "183 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "669 ms" }, { text: "290 ms" }] },
      ],
    },
    {
      name: "rust",
      files: "244 files · cargo test as the gate",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "89 ms" }, { text: "98 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "2.20 s" }, { text: "1.97 s" }] },
      ],
    },
    {
      name: "tree-10k",
      files: "10,001 files",
      rows: [
        { method: "land a branch · materialize --branch --push", cells: [{ text: "193 ms" }, { text: "493 ms" }] },
        { method: "land onto main · integrate ◆", cells: [{ text: "1.12 s" }, { text: "266 ms" }] },
      ],
    },
  ],
};

export const WORKSPACE: Table = {
  id: "workspace",
  title: "Inside the workspace",
  columns: ["graft (reflink)", "graft (FUSE)", "git worktree"],
  highlight: true,
  compare: "row",
  sources: [run(XFS_RUN, "workloads.md")],
  groups: [
    {
      name: "tree-10k",
      files: "10,001 files",
      rows: [
        { method: "write one 1 GiB file", cells: [{ text: "1.38 s" }, { text: "2.72 s" }, { text: "1.48 s", muted: true }] },
        { method: "write 10,000 small files", cells: [{ text: "301 ms" }, { text: "4.77 s" }, { text: "266 ms", muted: true }] },
        { method: "ripgrep", cells: [{ text: "38 ms" }, { text: "149 ms" }, { text: "40 ms", muted: true }] },
        { method: "find", cells: [{ text: "6 ms" }, { text: "23 ms" }, { text: "6 ms", muted: true }] },
        { method: "git status", cells: [{ text: "41 ms" }, { text: "49 ms" }, { text: "41 ms", muted: true }] },
      ],
    },
    {
      name: "rust",
      files: "244 files",
      rows: [
        { method: "cold cargo build", cells: [{ text: "511 ms" }, { text: "1.02 s" }, { text: "468 ms", muted: true }] },
        { method: "cargo test", cells: [{ text: "717 ms" }, { text: "882 ms" }, { text: "803 ms", muted: true }] },
      ],
    },
  ],
};

/** Every table, in the order /benchmarks shows them. */
export const TABLES: Table[] = [CREATE, EXT4_TABLE, LANDING_TABLE, WORKSPACE];

/**
 * One figure the home band shows: a cell from CREATE, with the git worktree
 * row's cell in the same column beside it. Read, never retyped, so the band
 * cannot drift from /benchmarks.
 */
export type Figure = {
  value: string;
  against: string;
  /** The fixture's directory name in CREATE, e.g. "tree-10k". */
  fixture: string;
  /** Its size without the agent count, e.g. "10,001 files". */
  files: string;
  column: string;
  method: string;
};

function figure(fixture: string, column: string, method: string): Figure {
  const group = CREATE.groups.find((g) => g.name === fixture);
  const at = CREATE.columns.indexOf(column);
  if (!group || at < 0) throw new Error(`CREATE has no "${fixture}" group with a "${column}" column`);
  const row = group.rows.find((r) => r.method === method);
  const base = group.rows.find((r) => r.worktree);
  if (!row || !base) throw new Error(`CREATE's "${fixture}" group has no "${method}" and worktree rows`);
  const value = row.cells[at];
  const other = base.cells[at];
  // A flagged cell is not like-for-like; the band may only headline a fair one.
  if (value.flag) throw new Error(`CREATE ${fixture} ${column} ${method} is flagged`);
  return {
    value: value.text,
    against: other.text,
    fixture,
    files: group.files.replace(/ · \d+ agents?$/, ""),
    column,
    method,
  };
}

/** The home band's three numbers: create, disk per agent, and the largest fixture. */
export const BAND = {
  create: figure("tree-10k", "Create", "graft (FUSE)"),
  disk: figure("tree-10k", "Disk per agent", "graft (FUSE)"),
  largest: figure("tree-100k", "Create", "graft (FUSE)"),
};
