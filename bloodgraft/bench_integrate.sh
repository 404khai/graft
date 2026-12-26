#!/bin/sh
# Benchmark 4 sequential graft integrations on the tree-10k/tree-100k fixtures.
# Usage: ./bench_integrate.sh <rust-graft> <blood-binary> <fixture-dir> [runs]
set -eu
RUST=${1:?rust graft binary}
BLOOD=${2:?blood binary}
FIX=${3:?fixture dir}
RUNS=${4:-3}
BASE=$(git -C "$FIX" rev-parse HEAD)
FX=$(basename "$FIX")
one() {
  tool=$1; bin=$2; run=$3
  root=/tmp/intbench-root-$tool-$FX
  home=/tmp/intbench-home-$tool-$FX-$run
  if [ ! -d "$root/.git" ]; then git clone -q "$FIX" "$root"; fi
  git -C "$root" config user.name Bench
  git -C "$root" config user.email bench@example.invalid
  git -C "$root" reset -q --hard "$BASE"
  git -C "$root" clean -q -fdx
  rm -rf "$home"; mkdir -p "$home"
  export GRAFT_HOME="$home" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
  cd "$root"
  "$bin" init >/dev/null
  for g in g1 g2 g3 g4; do "$bin" new "$g" >/dev/null; done
  printf 'edit\n' >> "$("$bin" path g1)/src/d00000/f000000.dat"
  printf 'edit\n' >> "$("$bin" path g2)/src/d00001/f000100.dat"
  printf 'edit\n' >> "$("$bin" path g3)/src/d00002/f000200.dat"
  printf 'edit\n' >> "$("$bin" path g4)/src/d00003/f000300.dat"
  s=$(date +%s%N)
  set +e
  "$bin" integrate g1 g2 g3 g4 --onto main --update-checkout --test true >/dev/null 2>&1
  code=$?
  set -e
  e=$(date +%s%N)
  echo "$FX,$tool,$run,$(( (e-s)/1000000 )),$code"
  rm -rf "$home"
}
echo "fixture,tool,run,ms,code"
run=1
while [ "$run" -le "$RUNS" ]; do
  one rust "$RUST" "$run"
  one blood "$BLOOD" "$run"
  run=$((run+1))
done
