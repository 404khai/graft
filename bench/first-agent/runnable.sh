#!/usr/bin/env bash
# Time and peak memory until an agent could run the test suite: `graft new`
# (which builds the layer) against `git worktree add` plus the `npm ci` a
# worktree needs before its tests run. Prints `label,fixture,metric,value`.
#
#   bench/first-agent/runnable.sh GRAFT_BINARY WORK_DIR LABEL [RUNS]
#
# WORK_DIR holds the harness's fixtures. Each round uses a fresh
# `$GRAFT_HOME`, so graft's first agent really builds the layer.
set -uo pipefail

graft=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$2
label=$3
runs=${4:-5}
row() { printf '%s,%s,%s,%s\n' "$label" "$1" "$2" "$3"; }
# peak <args...> -> "rss_kb wall_s" of the whole process tree
peak() { /usr/bin/time -f "%M %e" "$@" 2>&1 >/dev/null | tail -1 || true; }

install=(npm ci --offline --no-audit --no-fund --ignore-scripts)

for fx in small medium; do
  repo=$work/fixtures/$fx
  [ -d "$repo" ] || continue
  cd "$repo" || continue
  for run in $(seq 1 "$runs"); do
    # graft: one command, layer build included
    export GRAFT_HOME=$work/runnable-$label-$fx
    rm -rf "$GRAFT_HOME"
    "$graft" init >/dev/null 2>&1
    "$graft" trust >/dev/null 2>&1
    read -r rss secs <<<"$(peak "$graft" new agent)"
    row "$fx" graft-runnable-rss-kb "$rss"
    row "$fx" graft-runnable-s "$secs"
    read -r rss secs <<<"$(peak "$graft" prune agent --force --wait)"
    row "$fx" graft-prune-rss-kb "$rss"
    rm -rf "$GRAFT_HOME"

    # worktree: create, then the install its tests need, as one sequence
    wt=$work/wt-$label-$fx-$run
    rm -rf "$wt"
    read -r rss secs <<<"$(peak sh -c "git worktree add -q --detach '$wt' HEAD && cd '$wt' && ${install[*]}")"
    row "$fx" worktree-runnable-rss-kb "$rss"
    row "$fx" worktree-runnable-s "$secs"
    read -r rss secs <<<"$(peak git worktree remove --force "$wt")"
    row "$fx" worktree-prune-rss-kb "$rss"
    rm -rf "$wt"
  done
done

# The claim is about a workspace whose tests can run: check that both are.
for fx in small medium; do
  repo=$work/fixtures/$fx
  [ -d "$repo" ] || continue
  export GRAFT_HOME=$work/check-$fx
  rm -rf "$GRAFT_HOME"
  ( cd "$repo" && "$graft" init >/dev/null 2>&1 && "$graft" trust >/dev/null 2>&1 \
    && "$graft" new agent >/dev/null 2>&1 )
  path=$("$graft" --root "$repo" path agent 2>/dev/null || true)
  if ( cd "$path" && npm test --silent >/dev/null 2>&1 ); then
    row "$fx" graft-test-passes yes
  else
    row "$fx" graft-test-passes no
  fi
  rm -rf "$GRAFT_HOME"
  wt=$work/check-wt-$fx
  rm -rf "$wt"
  ( cd "$repo" && git worktree add -q --detach "$wt" HEAD && cd "$wt" && "${install[@]}" >/dev/null 2>&1 )
  if ( cd "$wt" && npm test --silent >/dev/null 2>&1 ); then
    row "$fx" worktree-test-passes yes
  else
    row "$fx" worktree-test-passes no
  fi
  ( cd "$repo" && git worktree remove --force "$wt" ) >/dev/null 2>&1
  rm -rf "$wt"
done
