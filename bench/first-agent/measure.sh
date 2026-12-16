#!/usr/bin/env bash
# Before/after measurements for GRAF-31 (what creating and removing a graft
# costs in time and memory). Prints `label,scenario,metric,value` rows.
#
#   bench/first-agent/measure.sh GRAFT_BINARY WORK_DIR LABEL [RUNS]
#
# WORK_DIR holds the harness's fixtures (generate them with
# `graft-bench fixture <name> WORK_DIR/fixtures`). RUNS defaults to 5 and are
# interleaved: the caller alternates two labels to cancel drift.
set -uo pipefail

graft=$1
work=$2
label=$3
runs=${4:-5}
now_ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'; }

# peak <args...> -> "rss_kb wall_s" of the whole process tree
peak() { /usr/bin/time -f "%M %e" "$@" 2>&1 >/dev/null | tail -1 || true; }

row() { printf '%s,%s,%s,%s\n' "$label" "$1" "$2" "$3"; }

for fx in small medium tree-10k tree-100k; do
  repo=$work/fixtures/$fx
  [ -d "$repo" ] || continue
  export GRAFT_HOME=$work/home-$label-$fx
  cd "$repo" || continue
  for run in $(seq 1 "$runs"); do
    rm -rf "$GRAFT_HOME"
    "$graft" init >/dev/null 2>&1
    "$graft" trust >/dev/null 2>&1
    read -r rss secs <<<"$(peak "$graft" new cold)"
    row "$fx" cold-create-rss-kb "$rss"; row "$fx" cold-create-s "$secs"
    read -r rss secs <<<"$(peak "$graft" new warm)"
    row "$fx" warm-create-rss-kb "$rss"; row "$fx" warm-create-s "$secs"
    read -r rss secs <<<"$(peak "$graft" prune warm --force --wait)"
    row "$fx" prune-rss-kb "$rss"; row "$fx" prune-s "$secs"
    "$graft" prune cold --force --wait >/dev/null 2>&1
  done
  rm -rf "$GRAFT_HOME"
done

# Peak memory follows the largest file, not the tree: one 256 MiB file whose
# Root copy was modified after the commit, so every graft writes it from the
# object store through the filter pipeline.
big=$work/big-one-file
if [ ! -d "$big/.git" ]; then
  rm -rf "$big"; mkdir -p "$big"; cd "$big" || exit 1
  git init -q -b main
  head -c $((256 * 1024 * 1024)) /dev/zero | tr '\0' 'a' > big.bin
  printf 'small\n' > small.txt
  git add -A && git -c user.email=b@b -c user.name=b commit -qm base
  printf 'b\n' >> big.bin
fi
export GRAFT_HOME=$work/home-$label-big
cd "$big" || exit 1
for run in $(seq 1 "$runs"); do
  rm -rf "$GRAFT_HOME"
  "$graft" init >/dev/null 2>&1
  "$graft" trust >/dev/null 2>&1
  read -r rss secs <<<"$(peak "$graft" new one)"
  row "one-256MiB-file" create-rss-kb "$rss"; row "one-256MiB-file" create-s "$secs"
  "$graft" prune one --force --wait >/dev/null 2>&1
done
rm -rf "$GRAFT_HOME"
