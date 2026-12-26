#!/usr/bin/env bash
# Parity check for the sandbox/telemetry/doctor-report seam: Blood vs Rust
# on the same fixture and command surface. Run from bloodgraft/.
set -u
ROOT=/workspace/graft
RUST="$ROOT/target/release/graft"
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
WORK="${TMPDIR:-/tmp}/bg-sandbox-parity-$$"
pass=0; fail=0
ok() { pass=$((pass+1)); echo "  ok   $*"; }
bad() { fail=$((fail+1)); echo "  FAIL $*"; }

mkdir -p "$WORK"
make_fixture() {
  local dir=$1
  rm -rf "$dir"; mkdir -p "$dir/src"
  cd "$dir"
  git init -q -b main
  git config user.email a@b.c; git config user.name t
  printf 'hello\n' > README.md
  printf 'pub fn a() -> u8 { 1 }\n' > src/lib.rs
  git add -A; git commit -qm init
}
make_fixture "$WORK/base"

setup_side() {
  local bin=$1 home=$2 tag=$3
  rm -rf "$WORK/repo-$tag" "$home"
  cp -a "$WORK/base" "$WORK/repo-$tag"
  cd "$WORK/repo-$tag"
  export GRAFT_HOME="$home"
  "$bin" init >/dev/null 2>&1
  "$bin" new g1 >/dev/null 2>&1
}
setup_side "$RUST" "$WORK/hr" rust
setup_side "$BLOOD" "$WORK/hb" blood

echo "== telemetry status/on/off =="
for tag in rust blood; do
  if [ "$tag" = rust ]; then bin=$RUST; home=$WORK/hr; else bin=$BLOOD; home=$WORK/hb; fi
  export GRAFT_HOME="$home"
  d="$WORK/$tag"; mkdir -p "$d"
  "$bin" telemetry status > "$d/status.txt" 2>&1; echo $? > "$d/status.code"
  "$bin" telemetry status --json > "$d/status.json" 2>&1
  "$bin" telemetry on > "$d/on.txt" 2>&1; echo $? > "$d/on.code"
  "$bin" telemetry status --json > "$d/on.json" 2>&1
  "$bin" ls >/dev/null 2>&1
  "$bin" telemetry show > "$d/show.txt" 2>&1
  "$bin" telemetry off > "$d/off.txt" 2>&1; echo $? > "$d/off.code"
  "$bin" telemetry status > "$d/status2.txt" 2>&1
done
for f in status.txt status.code status.json on.txt on.code on.json off.txt off.code status2.txt; do
  if diff -q "$WORK/rust/$f" "$WORK/blood/$f" >/dev/null 2>&1; then ok "telemetry $f byte-identical"
  else bad "telemetry $f differs"; diff "$WORK/rust/$f" "$WORK/blood/$f" | head -4; fi
done
python3 - "$WORK/rust/show.txt" "$WORK/blood/show.txt" <<'EOF'
import json,sys
a=json.loads(open(sys.argv[1]).read().strip())
b=json.loads(open(sys.argv[2]).read().strip())
for k in ("day","duration"):
    a.pop(k,None); b.pop(k,None)
sys.exit(0 if a==b else 1)
EOF
if [ $? = 0 ]; then ok "telemetry event payload matches"; else bad "telemetry event payload differs"; fi

echo "== telemetry config key =="
printf '[telemetry]\nendpoint = "https://telemetry.example.com/v1"\n' > "$WORK/hr/config.toml"
cp "$WORK/hr/config.toml" "$WORK/hb/config.toml"
GRAFT_HOME="$WORK/hr" "$RUST" telemetry status --json > "$WORK/rust/ep.json" 2>&1
GRAFT_HOME="$WORK/hb" "$BLOOD" telemetry status --json > "$WORK/blood/ep.json" 2>&1
if diff -q "$WORK/rust/ep.json" "$WORK/blood/ep.json" >/dev/null; then ok "endpoint config parsed the same"
else bad "endpoint config differs"; diff "$WORK/rust/ep.json" "$WORK/blood/ep.json" | head -4; fi
rm -f "$WORK/hr/config.toml" "$WORK/hb/config.toml"

echo "== doctor --report bundle =="
cd "$WORK/repo-rust"; GRAFT_HOME="$WORK/hr" "$RUST" doctor --report --json > "$WORK/rust/doc.json" 2>/dev/null; echo $? > "$WORK/rust/doc.code"
cd "$WORK/repo-blood"; GRAFT_HOME="$WORK/hb" "$BLOOD" doctor --report --json > "$WORK/blood/doc.json" 2>/dev/null; echo $? > "$WORK/blood/doc.code"
if diff -q "$WORK/rust/doc.code" "$WORK/blood/doc.code" >/dev/null; then ok "doctor exit code"; else bad "doctor exit code"; fi
python3 - "$WORK/hr" "$WORK/hb" "$WORK/rust/doc.json" "$WORK/blood/doc.json" <<'EOF'
import glob,json,sys
hr,hb,dr,db=sys.argv[1:5]
def keys(d,p=""):
    out=set()
    if isinstance(d,dict):
        for k,v in d.items():
            out.add(p+k); out|=keys(v,p+k+".")
    return out
r=json.load(open(glob.glob(hr+"/reports/*.json")[-1]))
b=json.load(open(glob.glob(hb+"/reports/*.json")[-1]))
kr,kb=keys(r),keys(b)
only_r=sorted(kr-kb); only_b=sorted(kb-kr)
if only_r or only_b:
    print(" report key mismatch: only rust",only_r[:10],"only blood",only_b[:10]); sys.exit(1)
dj_r=json.load(open(dr)); dj_b=json.load(open(db)); dj_r.pop("report",None); dj_b.pop("report",None)
if sorted(dj_r)!=sorted(dj_b):
    print(" doctor json keys differ"); sys.exit(1)
print(" bundle key set identical (%d paths)" % len(kr))
EOF
if [ $? = 0 ]; then ok "doctor --report bundle key set matches"; else bad "doctor --report bundle key set differs"; fi

echo "== graft run confinement =="
cd "$WORK/repo-rust"; GRAFT_HOME="$WORK/hr" "$RUST" run g1 -- sh -c 'echo in > made.txt; echo out > '"$WORK"'/rust-out.txt' >/dev/null 2>&1; echo $? > "$WORK/rust/run.code"
cd "$WORK/repo-blood"; GRAFT_HOME="$WORK/hb" "$BLOOD" run g1 -- sh -c 'echo in > made.txt; echo out > '"$WORK"'/blood-out.txt' >/dev/null 2>&1; echo $? > "$WORK/blood/run.code"
if [ "$(cat $WORK/rust/run.code)" = "$(cat $WORK/blood/run.code)" ] && [ ! -e "$WORK/rust-out.txt" ] && [ ! -e "$WORK/blood-out.txt" ]; then ok "outside write denied with the same exit code ($(cat $WORK/rust/run.code))"; else bad "outside write confinement differs"; fi
cd "$WORK/repo-rust"; GRAFT_HOME="$WORK/hr" "$RUST" run g1 --write "$WORK" -- sh -c 'echo x > '"$WORK"'/rust-w.txt' >/dev/null 2>&1; echo $? > "$WORK/rust/rw.code"
cd "$WORK/repo-blood"; GRAFT_HOME="$WORK/hb" "$BLOOD" run g1 --write "$WORK" -- sh -c 'echo x > '"$WORK"'/blood-w.txt' >/dev/null 2>&1; echo $? > "$WORK/blood/rw.code"
if [ "$(cat $WORK/rust/rw.code)" = "$(cat $WORK/blood/rw.code)" ] && [ -e "$WORK/rust-w.txt" ] && [ -e "$WORK/blood-w.txt" ]; then ok "--write allows a path outside the graft"; else bad "--write path differs"; fi
cd "$WORK/repo-rust"; GRAFT_HOME="$WORK/hr" "$RUST" run g1 --cwd /etc -- true >/dev/null 2>"$WORK/rust/cwd.err"; echo $? > "$WORK/rust/cwd.code"
cd "$WORK/repo-blood"; GRAFT_HOME="$WORK/hb" "$BLOOD" run g1 --cwd /etc -- true >/dev/null 2>"$WORK/blood/cwd.err"; echo $? > "$WORK/blood/cwd.code"
if [ "$(cat $WORK/rust/cwd.code)" = "$(cat $WORK/blood/cwd.code)" ] && grep -q "outside graft g1" "$WORK/blood/cwd.err"; then ok "--cwd outside the graft refused with the same exit code"; else bad "--cwd refusal differs"; fi

echo "== Landlock refusal text =="
if grep -q "this kernel does not enforce Landlock, so \`graft run\` cannot confine the command" "$ROOT/crates/graft-sandbox/src/lib.rs" && grep -q "this kernel does not enforce Landlock, so \`graft run\` cannot confine the command" "$ROOT/bloodgraft/src/sandbox.blood"; then
  ok "unsupported-Landlock refusal text matches the Rust source"
else bad "unsupported-Landlock refusal text differs"; fi

rm -rf "$WORK"
echo "pass=$pass fail=$fail"
[ "$fail" = 0 ]
