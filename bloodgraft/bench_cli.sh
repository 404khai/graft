#!/usr/bin/env bash
# End-to-end CLI benchmark: Rust `graft` vs Blood `bloodgraft` on the same
# fixtures, same operations, medians over runs, spread = (max-min)/median.
# Writes bloodgraft/results/cli.csv (fixture,tool,op,run,seconds,rss_kb).
set -euo pipefail
ROOT=/workspace/graft
RUST="$ROOT/target/release/graft"
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
BENCH="$ROOT/target/release/graft-bench"
OUT="$ROOT/bloodgraft/results/cli.csv"
WORK="${BENCH_WORK:-$HOME/.capy/work/bg-bench}"
RUNS="${RUNS:-3}"
FIXTURES="${FIXTURES:-small rust tree-10k}"
mkdir -p "$WORK/fixtures" "$(dirname "$OUT")"
[ -f "$OUT" ] || echo "fixture,tool,op,run,seconds,rss_kb" > "$OUT"

for fx in $FIXTURES; do
  if [ ! -d "$WORK/fixtures/$fx" ]; then
    "$BENCH" fixture "$fx" "$WORK/fixtures" >/dev/null
  fi
done

measure() { # label, outfile, command...
  local label=$1; shift
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$@" >/dev/null 2>/dev/null || true
  local sec rss
  read -r sec rss < "$WORK/t.txt"
  echo "$fx,$tool,$label,$run,$sec,$rss" >> "$OUT"
}

one_op() { # tool bin home run fixture
  local bin=$1 home=$2 r=$3 fx=$4
  rm -rf "$WORK/repo" "$home"
  cp -a "$WORK/fixtures/$fx" "$WORK/repo"
  cd "$WORK/repo"
  export GRAFT_HOME="$home"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" init >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,init,$r,$s,$m" >> "$OUT"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" new auth >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,new,$r,$s,$m" >> "$OUT"
  local P; P=$("$bin" path auth 2>/dev/null)
  echo "// change" >> "$P/README.md"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" status auth >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,status,$r,$s,$m" >> "$OUT"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" diff auth >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,diff,$r,$s,$m" >> "$OUT"
  "$bin" new feat >/dev/null 2>/dev/null
  local Q; Q=$("$bin" path feat 2>/dev/null)
  echo "// change two" >> "$Q/README.md"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" radar >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,radar,$r,$s,$m" >> "$OUT"
  /usr/bin/time -f "%e %M" -o "$WORK/t.txt" "$bin" prune auth --force >/dev/null 2>/dev/null
  read -r s m < "$WORK/t.txt"; echo "$fx,$tool,prune,$r,$s,$m" >> "$OUT"
  "$bin" prune feat --force >/dev/null 2>/dev/null || true
}

for fx in $FIXTURES; do
  for tool in rust blood; do
    if [ "$tool" = rust ]; then bin=$RUST; else bin=$BLOOD; fi
    for run in $(seq 1 "$RUNS"); do
      one_op "$bin" "$WORK/home-$tool" "$run" "$fx"
    done
  done
done
echo "wrote $OUT"
