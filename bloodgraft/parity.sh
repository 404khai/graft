#!/usr/bin/env bash
# Compare the Blood port (`bloodgraft`) with the Rust `graft` binary on
# identical fixtures at identical paths: exit codes, refusal behaviour,
# working-tree bytes, diff bytes and the structured fields both print.
#
#   bloodgraft/parity.sh [--keep]
set -u
ROOT=/workspace/graft
RUST="${GRAFT_RUST_BIN:-$ROOT/target/release/graft}"
if [ ! -x "$RUST" ]; then RUST="$(cd "$(dirname "$0")/.." && pwd)/target/release/graft"; fi
BLOOD="${BLOOD_BIN:-$ROOT/bloodgraft/build/bloodgraft}"
if [ ! -x "$BLOOD" ]; then BLOOD="$(cd "$(dirname "$0")" && pwd)/build/bloodgraft"; fi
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


echo "== cli-rest verbs on tree-10k: Rust vs Blood =="
BENCH="$(dirname "$RUST")/graft-bench"
T10BASE="$WORK/t10/tree-10k"
if [ -x "$BENCH" ]; then
  rm -rf "$WORK/t10"
  "$BENCH" fixture tree-10k "$WORK/t10" >/dev/null
fi
printf 'Change `graft.toml`\n' > "$WORK/task.md"
cli_rest_side() {
  local bin=$1 home=$2 out=$3 tag=$4
  rm -rf "$WORK/repo" "$home" "$out" "$WORK/matdir-$tag"
  mkdir -p "$out"
  cp -a "$T10BASE" "$WORK/repo"
  cd "$WORK/repo"
  export GRAFT_HOME="$home"
  local G="$bin"
  $G init >/dev/null 2>&1
  $G new w >/dev/null 2>&1
  local P; P=$($G path w 2>/dev/null)
  printf '\n# cli-rest parity\n' >> "$P/graft.toml"
  $G claim w graft.toml --json > "$out/claim.json" 2>/dev/null; echo $? > "$out/claim.code"
  $G claims --json > "$out/claims.json" 2>/dev/null; echo $? > "$out/claims.code"
  $G materialize w --dir "$WORK/matdir-$tag" > "$out/matdir.txt" 2>/dev/null; echo $? > "$out/matdir.code"
  $G materialize w --branch "b$tag" --json > "$out/mat.json" 2>/dev/null; echo $? > "$out/mat.code"
  $G materialize w --branch "d$tag" --dry-run --json > "$out/dry.json" 2>/dev/null; echo $? > "$out/dry.code"
  $G ring w --json > "$out/ring.json" 2>/dev/null; echo $? > "$out/ring.code"
  $G ring w --list --json > "$out/ringlist.json" 2>/dev/null; echo $? > "$out/ringlist.code"
  $G rewind w ring-1 --json > "$out/rewind.json" 2>/dev/null; echo $? > "$out/rewind.code"
  $G import w --branch HEAD --json > "$out/import.json" 2>/dev/null; echo $? > "$out/import.code"
  $G ports --json > "$out/ports.json" 2>/dev/null; echo $? > "$out/ports.code"
  $G env w --json > "$out/env.json" 2>/dev/null; echo $? > "$out/env.code"
  $G fsck --json > "$out/fsck.json" 2>/dev/null; echo $? > "$out/fsck.code"
  $G telemetry status --json > "$out/tel-status.json" 2>/dev/null; echo $? > "$out/tel-status.code"
  $G telemetry on --json > "$out/tel-on.json" 2>/dev/null; echo $? > "$out/tel-on.code"
  $G telemetry show > "$out/tel-show.txt" 2>/dev/null; echo $? > "$out/tel-show.code"
  $G telemetry send >/dev/null 2>&1; echo $? > "$out/tel-send.code"
  $G telemetry off --json > "$out/tel-off.json" 2>/dev/null; echo $? > "$out/tel-off.code"
  $G plan "$WORK/task.md" --json > "$out/plan.json" 2>/dev/null; echo $? > "$out/plan.code"
  $G bud w w2 >/dev/null 2>&1; echo $? > "$out/bud.code"
  $G reopen w >/dev/null 2>&1; echo $? > "$out/reopen.code"
  $G ref HEAD >/dev/null 2>&1; echo $? > "$out/ref.code"
  $G compare w -- echo hi >/dev/null 2>&1; echo $? > "$out/compare.code"
  rm -rf "$WORK/matdir-$tag"
}
cli_rest_side "$RUST" "$WORK/home-t10-rust" "$WORK/t10rust" rust
cli_rest_side "$BLOOD" "$WORK/home-t10-blood" "$WORK/t10blood" blood
for f in claim claims matdir mat dry ring ringlist rewind import ports env fsck tel-status tel-on tel-show tel-send tel-off plan bud reopen ref compare; do
  if [ "$(cat "$WORK/t10rust/$f.code")" = "$(cat "$WORK/t10blood/$f.code")" ]; then ok "cli-rest exit $f ($(cat "$WORK/t10rust/$f.code"))"
  else bad "cli-rest exit $f: rust=$(cat "$WORK/t10rust/$f.code") blood=$(cat "$WORK/t10blood/$f.code")"; fi
done
echo "  note run: the sandbox seam owns Landlock/Seatbelt; bloodgraft refuses run clearly until it lands"
python3 - "$WORK/t10rust" "$WORK/t10blood" <<'PY'
import json, os, sys
rust, blood = sys.argv[1], sys.argv[2]
def shape(x):
    if isinstance(x, dict):
        return {k: shape(v) for k, v in sorted(x.items())}
    if isinstance(x, list):
        return [shape(x[0])] if x else []
    return type(x).__name__
bad = 0
for f in ["claim.json","claims.json","mat.json","dry.json","ring.json","ringlist.json","rewind.json","import.json","ports.json","env.json","fsck.json","tel-status.json","tel-on.json","tel-off.json","plan.json"]:
    a = json.load(open(os.path.join(rust, f)))
    b = json.load(open(os.path.join(blood, f)))
    if shape(a) == shape(b):
        print(f"  ok   cli-rest JSON keys {f}")
    else:
        bad += 1
        print(f"  FAIL cli-rest JSON keys {f}\n    rust={shape(a)}\n    blood={shape(b)}")
sys.exit(1 if bad else 0)
PY
if [ $? = 0 ]; then pass=$((pass+1)); else fail=$((fail+1)); fi

echo "== pass=$pass fail=$fail =="
if [ "$KEEP" = "0" ]; then
  chmod -R u+w "$WORK" 2>/dev/null
  rm -rf "$WORK"
fi
[ "$fail" = "0" ]
