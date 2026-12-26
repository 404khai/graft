#!/usr/bin/env bash
# CLI-rest benchmark: Rust graft vs bloodgraft on tree-10k for the verbs
# ported in the cli-rest seam. medians over >= 3 runs, spread = (max-min)/median.
set -euo pipefail
ROOT=/workspace/graft
RUST="${GRAFT_RUST_BIN:-$ROOT/target/release/graft}"
if [ ! -x "$RUST" ]; then RUST="$(cd "$(dirname "$0")/.." && pwd)/target/release/graft"; fi
BLOOD="${BLOOD_BIN:-$ROOT/bloodgraft/build/bloodgraft}"
if [ ! -x "$BLOOD" ]; then BLOOD="$(cd "$(dirname "$0")" && pwd)/build/bloodgraft"; fi
BENCH="$(dirname "$RUST")/graft-bench"
OUT="$(cd "$(dirname "$0")" && pwd)/results/cli_rest.csv"
WORK="${BENCH_WORK:-$HOME/.capy/work/bg-bench-cli-rest}"
RUNS="${RUNS:-3}"
mkdir -p "$WORK" "$(dirname "$OUT")"
if [ ! -d "$WORK/fixtures/tree-10k" ]; then
  "$BENCH" fixture tree-10k "$WORK/fixtures" >/dev/null
fi
echo "tool,op,run,seconds" > "$OUT"
printf 'Change `graft.toml`\n' > "$WORK/task.md"

one_op() {
  local bin=$1 home=$2 tag=$3 r=$4
  rm -rf "$WORK/repo" "$home"
  cp -a "$WORK/fixtures/tree-10k" "$WORK/repo"
  cd "$WORK/repo"
  export GRAFT_HOME="$home"
  "$bin" init >/dev/null 2>&1
  "$bin" new w >/dev/null 2>&1
  local P; P=$("$bin" path w 2>/dev/null)
  printf '\n# bench\n' >> "$P/graft.toml"
  local t
  for op in ring list materialize import plan ports fsck; do
    case $op in
      ring) cmd=("$bin" ring w "r$tag$r") ;;
      list) cmd=("$bin" ring w --list) ;;
      materialize) cmd=("$bin" materialize w --branch "b$tag$r" --json) ;;
      import) cmd=("$bin" import w --branch HEAD --json) ;;
      plan) cmd=("$bin" plan "$WORK/task.md" --json) ;;
      ports) cmd=("$bin" ports --json) ;;
      fsck) cmd=("$bin" fsck --json) ;;
    esac
    /usr/bin/time -f "%e" -o "$WORK/t.txt" "${cmd[@]}" >/dev/null 2>/dev/null || true
    t=$(cat "$WORK/t.txt")
    echo "$tag,$op,$r,$t" >> "$OUT"
    if [ "$op" = materialize ]; then
      # keep subsequent materialize runs on distinct branches; objects stay warm
      :
    fi
  done
}

for tag in rust blood; do
  if [ "$tag" = rust ]; then bin=$RUST; else bin=$BLOOD; fi
  for r in $(seq 1 "$RUNS"); do
    one_op "$bin" "$WORK/home-$tag-$r" "$tag" "$r"
  done
done

python3 - "$OUT" <<'PY'
import csv, sys, statistics, collections
rows = collections.defaultdict(list)
for r in csv.DictReader(open(sys.argv[1])):
    rows[(r["tool"], r["op"])].append(float(r["seconds"]))
ops = sorted({op for (_, op) in rows})
print(f"{'op':12} {'rust median (spread)':24} {'blood median (spread)':24} ratio")
for op in ops:
    vals = {}
    for tool in ("rust", "blood"):
        xs = rows[(tool, op)]
        med = statistics.median(xs)
        spread = (max(xs) - min(xs)) / med * 100 if med else 0
        vals[tool] = (med, spread)
    ratio = vals["blood"][0] / vals["rust"][0] if vals["rust"][0] else 0
    print(f"{op:12} {vals['rust'][0]:.3f} s ({vals['rust'][1]:.0f}%){'':8} {vals['blood'][0]:.3f} s ({vals['blood'][1]:.0f}%){'':8} {ratio:.2f}x")
PY
echo "wrote $OUT"
