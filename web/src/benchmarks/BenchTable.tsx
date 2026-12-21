import type { Row, Table } from "./tables";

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

/** One benchmark table, its footnotes and the run files it reads. */
export function BenchTable({ table }: { table: Table }) {
  return (
    <div className="compare-block" id={`bench-${table.id}`}>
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
