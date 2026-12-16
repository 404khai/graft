#!/bin/bash
# A real build inside each workspace: the graft repo's sources copied into a
# workspace made from a fixture, then `cargo build --release` of the CLI, with
# a warm registry and a cold target directory.
#
# usage: build.sh WORK_ROOT FIXTURE OUT_DIR [METHODS] [REPS]
set -u
WORK=$1
FIXTURE=$2
OUT=$3
METHODS=${4:-copy,fuse,worktree}
REPS=${REPS:-2}
GRAFT=/workspace/graft/target/release/graft
SRC=/workspace/graft

mkdir -p "$OUT"
printf 'method,run,build_s\n' > "$OUT/build.csv"

for method in ${METHODS//,/ }; do
  for r in $(seq "$REPS"); do
    if [ "$method" = worktree ]; then
      rm -rf "$WORK/wt"
      git -C "$FIXTURE" worktree prune >/dev/null 2>&1
      git -C "$FIXTURE" worktree add --detach "$WORK/wt" >/dev/null 2>&1
      WS="$WORK/wt"
    else
      export GRAFT_HOME="$WORK/home-$method"
      ( cd "$FIXTURE" && $GRAFT init >/dev/null 2>&1 && $GRAFT trust >/dev/null 2>&1 )
      ( cd "$FIXTURE" && $GRAFT prune "b$r" --force >/dev/null 2>&1 )
      be="$method"; [ "$be" = copy ] && be=reflink
      ( cd "$FIXTURE" && $GRAFT new "b$r" --backend "$be" >/dev/null 2>&1 )
      WS=$( cd "$FIXTURE" && $GRAFT path "b$r" )
    fi
    mkdir -p "$WS/build"
    rsync -a --no-group --exclude target --exclude .git --exclude .github \
      "$SRC/" "$WS/build/"
    sync
    a=$(date +%s%N)
    ( cd "$WS/build" && CARGO_NET_OFFLINE=true CARGO_TARGET_DIR="$WS/build/target" \
        cargo build --release -p graft-cli --quiet )
    status=$?
    b=$(date +%s%N)
    printf '%s,%s,%s,%s\n' "$method" "$r" "$(awk -v a="$a" -v b="$b" 'BEGIN { printf "%.3f", (b - a) / 1000000000 }')" "$status" >> "$OUT/build.csv"
    echo "== $method run $r: $(tail -1 "$OUT/build.csv")"
    rm -rf "$WS/build"
    if [ "$method" = worktree ]; then
      git -C "$FIXTURE" worktree remove --force "$WORK/wt" >/dev/null 2>&1
      git -C "$FIXTURE" worktree prune >/dev/null 2>&1
    else
      ( cd "$FIXTURE" && GRAFT_HOME="$WORK/home-$method" $GRAFT prune "b$r" --force >/dev/null 2>&1 )
    fi
  done
done
cat "$OUT/build.csv"
