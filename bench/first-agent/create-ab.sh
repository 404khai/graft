#!/usr/bin/env bash
# Alternate two `graft` binaries over one fixture and print create samples, so
# machine drift hits both alike. Prints `label,fixture,metric,value`.
#
#   bench/first-agent/create-ab.sh BIN_A BIN_B LABEL_A LABEL_B FIXTURE [RUNS]
set -uo pipefail

a=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
b=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
label_a=$3
label_b=$4
fixture=$5
runs=${6:-5}
work=${WORK:-/tmp/fs/mnt/xfs}
cd "$work/fixtures/$fixture" || exit 1

for _ in $(seq 1 "$runs"); do
  for pair in "$label_a:$a" "$label_b:$b"; do
    label=${pair%%:*}
    bin=${pair#*:}
    export GRAFT_HOME=$work/ab-$label-$fixture
    rm -rf "$GRAFT_HOME"
    "$bin" init >/dev/null 2>&1
    "$bin" trust >/dev/null 2>&1
    read -r rss secs <<<"$(/usr/bin/time -f "%M %e" "$bin" new agent 2>&1 >/dev/null | tail -1)"
    printf '%s,%s,create-rss-kb,%s\n%s,%s,create-s,%s\n' \
      "$label" "$fixture" "$rss" "$label" "$fixture" "$secs"
    "$bin" prune agent --force --wait >/dev/null 2>&1
    rm -rf "$GRAFT_HOME"
  done
done
