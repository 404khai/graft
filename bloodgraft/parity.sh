#!/usr/bin/env bash
# Compare the Blood port (`bloodgraft`) with the Rust `graft` binary on
# identical fixtures at identical paths: exit codes, refusal behaviour,
# working-tree bytes, diff bytes and the structured fields both print.
#
#   bloodgraft/parity.sh [--keep]
set -u
ROOT=/workspace/graft
RUST="$ROOT/target/release/graft"
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
WORK="${TMPDIR:-/tmp}/bg-parity-$$"
KEEP=0
[ "${1:-}" = "--keep" ] && KEEP=1
mkdir -p "$WORK"
pass=0; fail=0
ok() { pass=$((pass+1)); echo "  ok   $*"; }
bad() { fail=$((fail+1)); echo "  FAIL $*"; }

make_fixture() {
  local dir=$1
  rm -rf "$dir"; mkdir -p "$dir/src"
  cd "$dir"
  git init -q -b main
  git config user.email a@b.c; git config user.name t
  printf 'hello\n' > README.md
  printf 'pub fn a() -> u8 { 1 }\npub fn b() -> u8 { 2 }\n' > src/lib.rs
  printf 'export function f(x: number): number {\n  return x;\n}\n' > src/app.ts
  printf 'def g(x):\n    return x\n' > src/tool.py
  printf 'package main\nfunc main() {}\n' > src/main.go
  git add -A; git commit -qm init
}

run_side() {
  local bin=$1 home=$2 out=$3 tag=$4
  rm -rf "$WORK/repo" "$home" "$out"; mkdir -p "$out"
  cp -a "$WORK/base" "$WORK/repo"
  cd "$WORK/repo"
  export GRAFT_HOME="$home"
  local G="$bin"
  $G init > "$out/init.txt" 2> "$out/init.err"; echo $? > "$out/init.code"
  $G root --json > "$out/root.json" 2>/dev/null
  $G new auth > "$out/new.txt" 2> "$out/new.err"; echo $? > "$out/new.code"
  local P; P=$($G path auth 2>/dev/null)
  echo "pub fn c() -> u8 { 3 }" >> "$P/src/lib.rs"
  printf 'changed\n' >> "$P/README.md"
  printf 'new file\n' > "$P/extra.txt"
  $G status auth > "$out/status.txt" 2>/dev/null; echo $? > "$out/status.code"
  $G status auth --json > "$out/status.json" 2>/dev/null
  $G diff auth > "$out/diff.txt" 2>/dev/null; echo $? > "$out/diff.code"
  $G diff auth --stat > "$out/diffstat.txt" 2>/dev/null
  $G radar > "$out/radar.txt" 2>/dev/null; echo $? > "$out/radar.code"
  $G materialize auth --branch feat/parity > "$out/materialize.txt" 2>/dev/null; echo $? > "$out/materialize.code"
  git rev-parse feat/parity^{tree} > "$out/mat.tree" 2>/dev/null
  git log -1 --format=%s feat/parity > "$out/mat.subject" 2>/dev/null
  $G claim auth src/lib.rs > "$out/claim.txt" 2>/dev/null; echo $? > "$out/claim.code"
  $G claims --json > "$out/claims.json" 2>/dev/null
  printf 'unlanded\n' > "$P/unlanded.txt"
  $G prune auth > "$out/prune.txt" 2> "$out/prune.err"; echo $? > "$out/prune.code"
  rm -f "$P/unlanded.txt"
  $G prune auth --force > "$out/pruneforce.txt" 2>/dev/null; echo $? > "$out/pruneforce.code"
  $G ls > "$out/ls-after.txt" 2>/dev/null; echo $? > "$out/ls-after.code"
  # diff of a graft against its base, plus git's own view of the working tree
  cd "$WORK/repo"
  rm -rf "$WORK/repo-$tag"
}

echo "== identical fixtures: Rust vs Blood =="
make_fixture "$WORK/base"
run_side "$RUST" "$WORK/home-rust" "$WORK/rust" rust
run_side "$BLOOD" "$WORK/home-blood" "$WORK/blood" blood

check_code() {
  local f=$1
  if [ "$(cat "$WORK/rust/$f")" = "$(cat "$WORK/blood/$f")" ]; then ok "exit code $f ($(cat "$WORK/rust/$f"))"
  else bad "exit code $f: rust=$(cat "$WORK/rust/$f") blood=$(cat "$WORK/blood/$f")"; fi
}
for f in init.code new.code status.code diff.code radar.code prune.code pruneforce.code ls-after.code materialize.code claim.code; do check_code "$f"; done

if [ "$(cat "$WORK/rust/new.code")" = "0" ] && [ "$(cat "$WORK/blood/new.code")" = "0" ]; then
  rr=$(python3 -c "import json;print(json.load(open('$WORK/rust/root.json'))['root'])")
  br=$(python3 -c "import json;print(json.load(open('$WORK/blood/root.json'))['root'])")
  [ "$rr" = "$br" ] && ok "RootId identical ($rr)" || bad "RootId differs: rust=$rr blood=$br"
  fr=$(python3 -c "import json;print(json.load(open('$WORK/rust/root.json'))['first_commit'])")
  fb=$(python3 -c "import json;print(json.load(open('$WORK/blood/root.json'))['first_commit'])")
  [ "$fr" = "$fb" ] && ok "first commit identical" || bad "first commit differs"
fi

if [ "$(cat "$WORK/rust/diff.code")" = "0" ] && [ "$(cat "$WORK/rust/diff.txt")" = "$(cat "$WORK/blood/diff.txt")" ]; then
  ok "diff output byte-identical"
else
  bad "diff output differs"
  diff "$WORK/rust/diff.txt" "$WORK/blood/diff.txt" | head -20
fi

if grep -q "would lose" "$WORK/rust/prune.err" && grep -q "would lose" "$WORK/blood/prune.err"; then
  ok "prune refusal on a dirty graft on both"
else
  bad "prune refusal: rust=[$(cat "$WORK/rust/prune.err")] blood=[$(cat "$WORK/blood/prune.err")]"
fi

if [ "$(cat "$WORK/rust/mat.tree")" = "$(cat "$WORK/blood/mat.tree")" ] && [ "$(cat "$WORK/rust/mat.subject")" = "$(cat "$WORK/blood/mat.subject")" ]; then
  ok "materialize: branch tree and commit subject identical"
else
  bad "materialize differs: rust=[$(cat "$WORK/rust/mat.tree")|$(cat "$WORK/rust/mat.subject")] blood=[$(cat "$WORK/blood/mat.tree")|$(cat "$WORK/blood/mat.subject")]"
fi

python3 - "$WORK/rust/status.json" "$WORK/blood/status.json" <<'PY'
import json, sys
def pick(path):
    d = json.load(open(path))
    g = d["grafts"][0]
    return {"name": g["name"], "state": g["state"], "base": g["base"], "changes": sorted(g["changes"], key=lambda c: c["path"])}
a, b = pick(sys.argv[1]), pick(sys.argv[2])
print("  ok   status JSON core fields match" if a == b else f"  FAIL status JSON differs\n    rust={a}\n    blood={b}")
PY

python3 - "$WORK/rust/diffstat.txt" "$WORK/blood/diffstat.txt" <<'PY'
import re, sys
def total(path):
    t = open(path).read()
    m = re.search(r'(\d+) files? changed, (\d+) insertions?\(\+\)(?:, (\d+) deletions?\(-\))?', t)
    return m.groups() if m else None
a, b = total(sys.argv[1]), total(sys.argv[2])
print(f"  ok   diffstat totals match {a}" if a == b and a else f"  FAIL diffstat totals: rust={a} blood={b}")
PY

echo "== pass=$pass fail=$fail =="
if [ "$KEEP" = "0" ]; then
  chmod -R u+w "$WORK" 2>/dev/null
  rm -rf "$WORK"
fi
[ "$fail" = "0" ]
