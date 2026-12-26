#!/bin/bash
# Reproducible measurements for the Blood radar-symbol-scan spike.
# Usage: measure.sh <phase>   where phase = scan | overlaps | radar
set -u
ROOT=/workspace/graft
RUST=$ROOT/bloodgraft/rust-harness/target/release/symbols-harness
BLOOD=$ROOT/bloodgraft/build/bloodgraft
GRAFT=$ROOT/target/release/graft
WORK=$HOME/.capy/work/bloodgraft
FIX=$WORK/fixtures
OUT=$WORK/results
mkdir -p "$OUT"
csv() { echo "$1,$2,$3,$4,$5"; }

run_timed() { # label tool run cmd...
  local label="$1" tool="$2" run="$3"; shift 3
  local tf=$(mktemp)
  /usr/bin/time -f "%e,%M" -o "$tf" "$@" > /dev/null
  local line=$(cat "$tf"); rm -f "$tf"
  local secs=${line%,*} rss=${line#*,}
  csv "$label" "$tool" "$run" "$secs" "$rss"
}

phase=${1:-scan}
if [ "$phase" = scan ] || [ "$phase" = overlaps ]; then
  for name in radar-10k radar-100k; do
    dir="$FIX/$name"
    list="$OUT/$name.list"
    [ -f "$list" ] || (cd "$dir" && find src -type f | sort > "$list")
    home="/tmp/graft-home-${name/radar-/radar}"
    A=$(echo "$home"/roots/*/mounts/a)
    Bb=$(echo "$home"/roots/*/mounts/b)
    for run in 1 2 3; do
      if [ "$phase" = scan ]; then
        run_timed "$name" rust "$run" "$RUST" scan "$dir" "$A" "$list"
        run_timed "$name" blood "$run" "$BLOOD" scan "$dir" "$A" "$list"
      else
        run_timed "$name" rust "$run" "$RUST" overlaps "$dir" "$A" "$Bb" "$list"
        run_timed "$name" blood "$run" "$BLOOD" overlaps "$dir" "$A" "$Bb" "$list"
      fi
    done
    if [ "$phase" = scan ]; then
      "$RUST" scan "$dir" "$A" "$list" > "$OUT/$name.rust.scan"
      "$BLOOD" scan "$dir" "$A" "$list" > "$OUT/$name.blood.scan"
      cmp "$OUT/$name.rust.scan" "$OUT/$name.blood.scan" && echo "$name scan: byte-identical" >&2
    else
      "$RUST" overlaps "$dir" "$A" "$Bb" "$list" > "$OUT/$name.rust.overlaps"
      "$BLOOD" overlaps "$dir" "$A" "$Bb" "$list" > "$OUT/$name.blood.overlaps"
      cmp "$OUT/$name.rust.overlaps" "$OUT/$name.blood.overlaps" && echo "$name overlaps: byte-identical" >&2
    fi
  done
  for name in tree-10k tree-100k; do
    dir="$FIX/$name"
    list="$OUT/$name.list"
    [ -f "$list" ] || (cd "$dir" && find src -type f | sort > "$list")
    if [ "$name" = tree-10k ]; then home=/tmp/graft-home-10k; else home=/tmp/graft-home-stock100k; fi
    A=$(echo "$home"/roots/*/mounts/a)
    if [ "$phase" = scan ]; then
      for run in 1 2 3; do
        run_timed "$name" rust "$run" "$RUST" scan "$dir" "$A" "$list"
        run_timed "$name" blood "$run" "$BLOOD" scan "$dir" "$A" "$list"
      done
      "$RUST" scan "$dir" "$A" "$list" > "$OUT/$name.rust.scan"
      "$BLOOD" scan "$dir" "$A" "$list" > "$OUT/$name.blood.scan"
      cmp "$OUT/$name.rust.scan" "$OUT/$name.blood.scan" && echo "$name scan: byte-identical" >&2
    fi
  done
fi
if [ "$phase" = radar ]; then
  for name in radar-10k radar-100k tree-10k tree-100k; do
    dir="$FIX/$name"
    case "$name" in
      radar-10k) home=/tmp/graft-home-radar10k ;;
      radar-100k) home=/tmp/graft-home-radar100k ;;
      tree-10k) home=/tmp/graft-home-10k ;;
      tree-100k) home=/tmp/graft-home-stock100k ;;
    esac
    for run in 1 2 3; do
      run_timed "$name" graft-radar "$run" env GRAFT_HOME="$home" "$GRAFT" radar --root "$dir"
      run_timed "$name" graft-radar-json "$run" env GRAFT_HOME="$home" "$GRAFT" radar --json --root "$dir"
    done
  done
fi
