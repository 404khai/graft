import { Icon } from "../components/Icon";
import { BenchTable } from "../benchmarks/BenchTable";
import { HOME_TABLES } from "../benchmarks/tables";
import { WhereGraftsLose } from "../benchmarks/WhereGraftsLose";

/**
 * The home page's condensed view of the benchmarks: the two head-to-head
 * tables, drawn from the shared data in benchmarks/tables.ts. The full set
 * (landing, inside-the-workspace workloads, where grafts lose) is /benchmarks.
 */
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
          usable. Medians over three runs; every spread is in the run directory each table links.
        </p>
      </div>

      {HOME_TABLES.map((t) => (
        <BenchTable key={t.id} table={t} />
      ))}

      <div className="compare-notes">
        <WhereGraftsLose />
        <a href="/benchmarks">
          Landing, workloads and every spread <Icon name="arrow-right" size={14} />
        </a>
      </div>

      <p className="compare-source compare-method-note">
        The runs record <code>graft 0.3.0</code> and the commit they were measured on in their
        headers; every table is one pass on <code>main</code> at <code>3be53fc</code>, with the
        gate rendered from the same files. Reproduce any row with{" "}
        <a href="https://github.com/404khai/graft/blob/main/bench/run.sh">bench/run.sh</a>; the
        method is in <a href="https://github.com/404khai/graft/blob/main/bench/README.md">bench/README.md</a>.
      </p>
    </section>
  );
}
