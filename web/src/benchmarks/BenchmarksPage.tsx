import { Footer } from "../components/Footer";
import { Icon } from "../components/Icon";
import { Nav } from "../components/Nav";
import { BenchTable } from "./BenchTable";
import { RESULTS, TABLES } from "./tables";
import { WhereGraftsLose } from "./WhereGraftsLose";
import "../styles.css";
import "./benchmarks.css";

/** The page's contents, in the order the tables are shown, then the honest half. */
const SECTIONS = [
  ...TABLES.map((t) => ({ id: `bench-${t.id}`, label: t.title })),
  { id: "bench-loses", label: "Where grafts lose" },
];

export function Benchmarks() {
  return (
    <div className="rails">
      <Nav current="Benchmarks" />
      <main className="compare bench-page">
        <div className="section-head">
          <div>
            <span className="eyebrow">[02] Grafts vs worktrees</span>
            <h1>Measured, not promised.</h1>
          </div>
          <p>
            Four agents per fixture (one on the largest), each creating a workspace one after
            another on a 4-vCPU cloud VM with a dedicated XFS volume (reflinks), then a command
            that shows the workspace is usable. Medians over two or three runs; every spread is in
            the run directory each table links.
          </p>
        </div>

        <nav className="bench-contents" aria-label="On this page">
          {SECTIONS.map((s, i) => (
            <a key={s.id} href={`#${s.id}`}>
              <span aria-hidden="true">{String(i + 1).padStart(2, "0")}</span>
              {s.label}
            </a>
          ))}
        </nav>

        {TABLES.map((t) => (
          <BenchTable key={t.id} table={t} />
        ))}

        <div className="compare-notes bench-loses" id="bench-loses">
          <WhereGraftsLose />
          <a href="https://github.com/404khai/graft/tree/main/bench/results">
            Every table, gate and spread <Icon name="arrow-right" size={14} />
          </a>
        </div>

        <p className="compare-source compare-method-note">
          The runs record <code>graft 0.3.0</code> and the commit they were measured on in their
          headers; every table above is one pass on <code>main</code> at{" "}
          <code>3be53fc</code>, with the gate rendered from the same files. Reproduce any row with{" "}
          <a href="https://github.com/404khai/graft/blob/main/bench/run.sh">bench/run.sh</a>; the
          method is in <a href="https://github.com/404khai/graft/blob/main/bench/README.md">bench/README.md</a>.
          Each table's run directories are listed under it, and every one of them is in{" "}
          <a href={RESULTS}>bench/results</a>.
        </p>
      </main>
      <Footer />
    </div>
  );
}
