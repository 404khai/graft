/**
 * The honest half of the benchmarks: what a graft costs, in the same run files
 * the tables read. Shown on the home section and on /benchmarks.
 */
export function WhereGraftsLose() {
  return (
    <p>
      <b>Where grafts lose.</b> The lazy backend wins on creation and pays a read tax for it:
      inside a FUSE graft the first agent is ready in 3.33 s against 1.82 s, a cold{" "}
      <code>cargo build</code> takes 1.02 s against 468 ms, <code>find</code> is 3.7–7× a
      worktree's and <code>rg</code> about 4×, and 10,000 small writes cost 18–22×. On ext4,
      where a graft copies instead of reflinking, it still creates faster and its disk matches a
      worktree's. Landing onto <code>main</code> is a whole integrate against a single{" "}
      <code>git merge</code>, so the table labels it rather than scoring it. The rows and their
      spreads come from the run directories named above; nothing here is estimated.
    </p>
  );
}
