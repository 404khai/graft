#!/usr/bin/env bash
# Benchmark the sandboxed-run overhead: `graft run <graft> -- true` on the
# bench/graft-bench small fixture, Rust 0.5.0 vs bloodgraft.
set -u
ROOT=/workspace/graft
RUST="$ROOT/target/release/graft"
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
WORK="$HOME/.capy/work/sandbox-bench"
BENCH="$ROOT/target/release/graft-bench"
RUNS="${RUNS:-7}"
OUT="$ROOT/bloodgraft/results/sandbox.csv"

rm -rf "$WORK/fixture" "$WORK/hr" "$WORK/hb"
mkdir -p "$WORK"
[ -x "$BENCH" ] || (cd "$ROOT" && cargo build --release -p graft-bench >/dev/null 2>&1)
"$BENCH" fixture small "$WORK/fixture" >/dev/null 2>&1
cp -a "$WORK/fixture/small" "$WORK/repo"
cd "$WORK/repo"
rm -rf graft.toml node_modules
git add -A >/dev/null 2>&1
git -c user.email=a@b.c -c user.name=t commit -qm "bench fixture" >/dev/null 2>&1 || true

( export GRAFT_HOME="$WORK/hr"; "$RUST" init >/dev/null 2>&1; "$RUST" new g1 >/dev/null 2>&1 )
( export GRAFT_HOME="$WORK/hb"; "$BLOOD" init >/dev/null 2>&1; "$BLOOD" new g1 >/dev/null 2>&1 )

echo "command,tool,run,seconds" > "$OUT"
python3 - "$WORK" "$RUST" "$BLOOD" "$RUNS" "$OUT" <<'EOF'
import os,subprocess,sys,time,statistics
work,rust,blood,runs,out=sys.argv[1],sys.argv[2],sys.argv[3],int(sys.argv[4]),sys.argv[5]
repo=os.path.join(work,"repo")
rows=[]
for tool,binp,home in (("rust",rust,os.path.join(work,"hr")),("blood",blood,os.path.join(work,"hb"))):
    env=dict(os.environ, GRAFT_HOME=home)
    for _ in range(2):
        subprocess.run([binp,"run","g1","--","true"],cwd=repo,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
for n in range(runs):
    for tool,binp,home in (("rust",rust,os.path.join(work,"hr")),("blood",blood,os.path.join(work,"hb"))):
        env=dict(os.environ, GRAFT_HOME=home)
        t0=time.perf_counter()
        r=subprocess.run([binp,"run","g1","--","true"],cwd=repo,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        dt=time.perf_counter()-t0
        if r.returncode!=0: print("run failed",tool,r.returncode); sys.exit(1)
        rows.append((tool,n+1,dt))
        open(out,"a").write(f"run,{tool},{n+1},{dt:.4f}\n")
for tool in ("rust","blood"):
    xs=sorted(r[2] for r in rows if r[0]==tool)
    med=statistics.median(xs); spread=(max(xs)-min(xs))/med*100
    print(f"{tool}: runs={len(xs)} median={med*1000:.2f} ms spread={spread:.1f}% min={min(xs)*1000:.2f} max={max(xs)*1000:.2f}")
EOF
rm -rf "$WORK/fixture" "$WORK/repo" "$WORK/hr" "$WORK/hb"
