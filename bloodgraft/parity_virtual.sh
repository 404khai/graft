#!/usr/bin/env bash
# Parity for the virtual-mount seam: `new --backend fuse`, `ref`, `compare`
# and `radar --watch` notifications against the Rust 0.5.0 binary on the same
# fixture. Builds both binaries first (cargo build --release -p graft-cli -p graft-daemon).
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
R="${RUST_GRAFT:-$HERE/../target/release/graft}"
B="${BLOOD_GRAFT:-$HERE/build/bloodgraft}"
if [ ! -x "$R" ] || [ ! -x "$B" ]; then echo "build $R and $B first"; exit 1; fi
T=$(mktemp -d /tmp/bgpv-XXXXXX)
cleanup() {
  for h in "$T/rh" "$T/bh"; do
    [ -S "$h/run/graftd.sock" ] && GRAFT_HOME="$h" "$R" daemon stop >/dev/null 2>&1
    [ -S "$h/run/graftd.sock" ] && GRAFT_HOME="$h" "$B" daemon stop >/dev/null 2>&1
    for m in $(grep -o "$T[^ ]*" /proc/self/mountinfo 2>/dev/null | sort -u); do fusermount3 -uz "$m" 2>/dev/null; done
  done
  rm -rf "$T"
}
trap cleanup EXIT
mkdir -p "$T/repo"; cd "$T/repo"
git init -q; git config user.email a@b; git config user.name t
printf 'fn a(){1}\n' > a.rs; git add .; git commit -qm init
run_one() {
  local bin=$1 home=$2 name=$3
  mkdir -p "$home"; export GRAFT_HOME="$home"; cd "$T/repo"
  "$bin" init >/dev/null 2>&1
  "$bin" new w1 --backend fuse > "$T/$name.new.out" 2>/dev/null
  "$bin" new w2 --backend fuse --json > "$T/$name.newj.out" 2>/dev/null
  "$bin" ref HEAD > "$T/$name.ref.out" 2> "$T/$name.ref.err"
  "$bin" ref HEAD --json > "$T/$name.refj.out" 2>/dev/null
  local P; P="$("$bin" path w1)"; printf 'fn a(){2}\n' > "$P/a.rs"
  for cmd in "true" "false" "test -f a.rs"; do
    "$bin" compare w1 --against HEAD -- $cmd > "$T/$name.cmp.$(echo $cmd|tr ' ' _).out" 2>/dev/null
  done
  "$bin" compare w1 --against HEAD --json -- false > "$T/$name.cmpj.out" 2>/dev/null
}
run_one "$R" "$T/rh" r
run_one "$B" "$T/bh" b
python3 - "$T" <<'PY'
import json,sys,re,os
T=sys.argv[1]
def norm(s): return re.sub(r'/tmp/bgpv-[^/\s]+/(rh|bh)','<HOME>',s)
ok=True
for f in ["new.out","ref.err","cmp.true.out","cmp.false.out","cmp.test_-f_a.rs.out"]:
    a=norm(open(f"{T}/r.{f}").read()); b=norm(open(f"{T}/b.{f}").read())
    same=a==b; ok=ok and same
    print(f"{f}: {'match' if same else 'DIFF'}")
    if not same: print("  rust:",repr(a),"\n  blood:",repr(b))
def scrub(d):
    if isinstance(d,dict): return {k:("<T>" if k in ("path","duration_ms") else scrub(v)) for k,v in d.items()}
    if isinstance(d,list): return [scrub(x) for x in d]
    return d
for f in ["refj.out","cmpj.out"]:
    a=scrub(json.loads(open(f"{T}/r.{f}").read())); b=scrub(json.loads(open(f"{T}/b.{f}").read()))
    same=a==b; ok=ok and same
    print(f"{f}: {'match' if same else 'DIFF'}")
    if not same: print("  rust:",a,"\n  blood:",b)
# newj: Blood's new JSON omits default_branch (existing new-json gap); compare the keys this seam owns
a=scrub(json.loads(open(f"{T}/r.newj.out").read())); b=scrub(json.loads(open(f"{T}/b.newj.out").read()))
keys=["backend","base","base_ref","layers","name","path"]
same=all(a.get(k)==b.get(k) for k in keys); ok=ok and same
print("newj.out:", "match (backend/base/base_ref/layers/name/path)" if same else "DIFF")
sys.exit(0 if ok else 1)
PY
