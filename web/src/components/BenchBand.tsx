import { Icon } from "./Icon";
import { BAND } from "../benchmarks/tables";

/**
 * The home page's whole benchmark presence: one band. The tables, the landing
 * numbers and where grafts lose live on /benchmarks, and every number here is
 * read out of benchmarks/tables.ts rather than typed again.
 */
export function BenchBand() {
  const figures = [
    { label: `Create a graft · ${BAND.create.files}`, figure: BAND.create },
    { label: `Disk per agent · ${BAND.disk.files}`, figure: BAND.disk },
    { label: `Create, largest fixture · ${BAND.largest.files}`, figure: BAND.largest },
  ];

  return (
    <section className="bench-band" id="benchmarks">
      <div className="band-head">
        <div>
          <span className="eyebrow">[02] Grafts vs worktrees</span>
          <h2>Measured, not promised.</h2>
        </div>
        <a className="btn btn-ghost-dark" href="/benchmarks">
          Read the benchmarks <Icon name="arrow-right" />
        </a>
      </div>

      <dl className="band-figures">
        {figures.map(({ label, figure }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{figure.value}</dd>
            <span className="band-against">a git worktree: {figure.against}</span>
          </div>
        ))}
      </dl>

      <p className="band-note">
        Virtual grafts: {BAND.create.method}, which writes metadata instead of copying files. Medians
        over two or three runs on a 4-vCPU VM with a dedicated XFS volume, four agents per fixture
        (one on the largest). The reflink numbers, the workloads and where grafts lose are all on
        the benchmarks page.
      </p>
    </section>
  );
}
