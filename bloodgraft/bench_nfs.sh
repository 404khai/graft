#!/usr/bin/env bash
# Benchmark: bloodgraft NFSv3 graft (mount + list + write) vs Rust graft.
# The Rust NFS backend in graft-fs is compiled only on macOS
# (crates/graft-fs/tests/nfs_backend.rs is cfg(target_os = "macos")), so on
# this Linux box the Rust side is the reflink backend on the same fixture.
# Fixtures come from `graft-bench fixture small` (bench/graft-bench).
set -euo pipefail
ROOT=/workspace/graft
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
RUST="$ROOT/target/release/graft"
BENCH="$ROOT/target/release/graft-bench"
WORK="${BENCH_WORK:-$HOME/.capy/work/bg-nfs-bench}"
RUNS="${RUNS:-3}"
OUT="$ROOT/bloodgraft/results/nfs.csv"
mkdir -p "$WORK/fixtures" "$(dirname "$OUT")"
[ -f "$OUT" ] || echo "backend,fixture,op,run,ms" > "$OUT"
if [ ! -d "$WORK/fixtures/small" ]; then "$BENCH" fixture small "$WORK/fixtures" >/dev/null; fi
now_ms() { date +%s%N | cut -b1-13; }
add() { echo "$1,small,$2,$3,$4" >> "$OUT"; }

blood_run() {
  local r=$1 home="$WORK/home-blood-$r" repo="$WORK/repo-blood-$r"
  rm -rf "$home" "$repo"; cp -a "$WORK/fixtures/small" "$repo"
  cd "$repo"; export GRAFT_HOME="$home"
  "$BLOOD" init >/dev/null
  local t0=$(now_ms); "$BLOOD" new auth --backend nfs >/dev/null; local t1=$(now_ms)
  add blood new "$r" "$((t1-t0))"
  local P; P=$("$BLOOD" path auth)
  t0=$(now_ms)
  ("$BLOOD" nfs auth >"$WORK/server-$r.log" 2>&1 &)
  for _ in $(seq 1 100); do mount | grep -q " on $P " && break; sleep 0.05; done
  t1=$(now_ms); add blood mount "$r" "$((t1-t0))"
  t0=$(now_ms); ls "$P" >/dev/null; t1=$(now_ms); add blood ls "$r" "$((t1-t0))"
  t0=$(now_ms); printf 'bench\n' > "$P/bench-write.txt"; cat "$P/bench-write.txt" >/dev/null; t1=$(now_ms); add blood write "$r" "$((t1-t0))"
  t0=$(now_ms); "$BLOOD" nfs-unmount auth >/dev/null; t1=$(now_ms); add blood unmount "$r" "$((t1-t0))"
  "$BLOOD" prune auth --force >/dev/null 2>&1 || true
}

rust_run() {
  local r=$1 home="$WORK/home-rust-$r" repo="$WORK/repo-rust-$r"
  rm -rf "$home" "$repo"; cp -a "$WORK/fixtures/small" "$repo"
  cd "$repo"; export GRAFT_HOME="$home"
  "$RUST" init >/dev/null
  "$RUST" trust >/dev/null 2>&1 || true
  local t0=$(now_ms); "$RUST" new auth >/dev/null; local t1=$(now_ms)
  add rust new "$r" "$((t1-t0))"
  local P; P=$("$RUST" path auth)
  t0=$(now_ms); ls "$P" >/dev/null; t1=$(now_ms); add rust ls "$r" "$((t1-t0))"
  t0=$(now_ms); printf 'bench\n' > "$P/bench-write.txt"; cat "$P/bench-write.txt" >/dev/null; t1=$(now_ms); add rust write "$r" "$((t1-t0))"
  t0=$(now_ms); "$RUST" prune auth --force >/dev/null; t1=$(now_ms); add rust prune "$r" "$((t1-t0))"
}

for r in $(seq 1 "$RUNS"); do blood_run "$r"; rust_run "$r"; done
echo "wrote $OUT"
