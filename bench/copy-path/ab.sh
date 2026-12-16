#!/usr/bin/env bash
# Compares two `graft` binaries on workspace creation, one fixture size at a
# time, and prints a Markdown table.
#
#   bench/copy-path/ab.sh --work DIR --before PATH --after PATH [--runs 5]
#                         [--fixtures 1000:fx-1000,10000:fx-10000]
#
# Fixtures are `NAME:FILES` or `DIR:FILES`; the ones this harness generates
# are named `fx-<files>` (see `measure.py gen`). Run it on a dedicated
# volume: the numbers are wall time and free-space deltas.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
work="" before="" after="" runs=5
fixtures="fx-1000:1000,fx-10000:10000,fx-tiny100k:100000,fx-100000:100000"
while [[ $# -gt 0 ]]; do
  case $1 in
    --work) work=$2; shift 2 ;;
    --before) before=$2; shift 2 ;;
    --after) after=$2; shift 2 ;;
    --runs) runs=$2; shift 2 ;;
    --fixtures) fixtures=$2; shift 2 ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    *) echo "ab.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
[[ -n $work && -n $before && -n $after ]] || { sed -n '2,10p' "$0"; exit 2; }

# One measurement at a time: a second run on the same volume shares its
# bandwidth and moves every number.
# (The bracket keeps pgrep from matching this script's own command line.)
if pgrep -f 'graft[ ]new' >/dev/null || pgrep -f 'measure[.]py run' >/dev/null; then
  echo "ab.sh: another creation is running on this machine; stop it first" >&2
  exit 1
fi

csv=$work/ab.csv
: >"$csv"
echo "| fixture | before | after | change | \`git worktree add\` |"
echo "| --- | ---: | ---: | ---: | ---: |"
IFS=, read -ra specs <<<"$fixtures"
for spec in "${specs[@]}"; do
  dir=${spec%%:*}
  files=${spec##*:}
  for tag in before after; do
    bin=$([ "$tag" = before ] && echo "$before" || echo "$after")
    python3 "$root/bench/copy-path/measure.py" run --work "$work" --files "$files" \
      --dir "$dir" --runs "$runs" --graft "$bin" --label "$dir/$tag" --csv "$csv" \
      >"$work/$dir-$tag.json"
  done
  python3 - "$csv" "$dir" "$work/$dir-before.json" "$work/$dir-after.json" <<'PY'
import json
import sys

csv, dirname, before_json, after_json = sys.argv[1:5]
before = json.load(open(before_json))["summary"]
after = json.load(open(after_json))["summary"]
b, a, w = before["graft"]["median_s"], after["graft"]["median_s"], after["worktree"]["median_s"]
files = json.load(open(after_json))["fixture_files"]
print(f"| {dirname} ({files} files) | {b * 1000:.0f} ms | {a * 1000:.0f} ms "
      f"| {(a / b - 1) * 100:+.0f}% | {w * 1000:.0f} ms |")
for tag, data in (("before", before), ("after", after)):
    if data["graft"]["written"]:
        print(f"\n> warning: {tag} wrote {data['graft']['written']:.0f} files from "
              f"objects, not the copy path", file=sys.stderr)
PY
done
echo
echo "Raw samples: $csv"
