#!/usr/bin/env bash
# Parity check for the scheduler port (graft-sched: graph, communities,
# partitioner, plan id, --json, --apply) against the Rust 0.5.0 binary.
#
#   bloodgraft/sched_parity.sh [--rust PATH] [--blood PATH]
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
RUST="$ROOT/target/release/graft"
BLOOD="$ROOT/bloodgraft/build/bloodgraft"
while [ $# -gt 0 ]; do
  case "$1" in
    --rust) RUST="$2"; shift 2 ;;
    --blood) BLOOD="$2"; shift 2 ;;
    *) echo "usage: $0 [--rust PATH] [--blood PATH]"; exit 2 ;;
  esac
done
[ -x "$RUST" ] || { echo "missing Rust binary: $RUST"; exit 2; }
[ -x "$BLOOD" ] || { echo "missing Blood binary: $BLOOD"; exit 2; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/sched-parity.XXXXXX")
cleanup() { rm -rf "$WORK"; }
trap cleanup EXIT
PASS=0; FAIL=0
check() {
  local name="$1" a="$2" b="$3"
  if diff -q "$a" "$b" >/dev/null 2>&1; then
    echo "PASS  $name"; PASS=$((PASS+1))
  else
    echo "FAIL  $name"; diff -u "$a" "$b" | head -20; FAIL=$((FAIL+1))
  fi
}
init_repo() {
  git -C "$1" init -q -b main
  git -C "$1" add -A
  git -C "$1" -c user.name=parity -c user.email=p@e commit -qm fixture
}
plan_pair() {
  local name="$1" repo="$2" task="$3"
  local hr="$WORK/hr-$name" hb="$WORK/hb-$name"
  (cd "$repo" && GRAFT_HOME="$hr" "$RUST" init >/dev/null 2>&1 && GRAFT_HOME="$hr" "$RUST" plan --json "$task" > "$WORK/rust-$name.json" && GRAFT_HOME="$hr" "$RUST" plan "$task" > "$WORK/rust-$name.txt")
  (cd "$repo" && GRAFT_HOME="$hb" "$BLOOD" init >/dev/null 2>&1 && GRAFT_HOME="$hb" "$BLOOD" plan --json "$task" > "$WORK/blood-$name.json" && GRAFT_HOME="$hb" "$BLOOD" plan "$task" > "$WORK/blood-$name.txt")
  check "$name plan --json" "$WORK/rust-$name.json" "$WORK/blood-$name.json"
  check "$name plan text" "$WORK/rust-$name.txt" "$WORK/blood-$name.txt"
}

# 1. Multi-language fixture with imports and weights across rs/ts/tsx/py/go.
M="$WORK/multi"
mkdir -p "$M/src/b" "$M/py/pkg" "$M/web" "$M/cmd" "$M/lib"
printf 'module ex.com/m\n' > "$M/go.mod"
printf 'pub mod a;\npub mod b;\n// mod c; comment\npub fn root_value() -> u64 { 1 }\n' > "$M/src/lib.rs"
printf 'use crate::b::{Thing, helper};\nuse std::io;\npub fn run(t: Thing) -> u64 {\n    let s = "Thing helper fake";\n    // helper in comment\n    helper(t) + helper(t.clone())\n}\n' > "$M/src/a.rs"
printf 'pub struct Thing;\npub fn helper(_t: Thing) -> u64 { 42 }\nuse super::a;\n' > "$M/src/b/mod.rs"
printf "import { helper, Thing } from './b';\nimport type { Other } from \"./c\";\nexport function go(t: Thing): number {\n  // helper helper in a comment\n  const s = \"helper\";\n  return helper(t) + helper(t) + 1;\n}\n" > "$M/web/a.ts"
printf 'export function helper(x: number): number { return x + 1; }\nexport class Thing { m(): number { return 2; } }\n' > "$M/web/b.ts"
printf "import { helper } from './b';\nexport const V = () => <div>{helper(1)}</div>;\nexport type Other = { x: number };\n" > "$M/web/c.tsx"
: > "$M/py/pkg/__init__.py"
printf 'from .n import g\nfrom . import n\ndef use():\n    return g() + n.g()\n' > "$M/py/pkg/m.py"
printf 'def g():\n    return 1\nclass K:\n    def m(self):\n        return g()\n' > "$M/py/pkg/n.py"
printf 'package main\nimport (\n  "fmt"\n  "ex.com/m/lib"\n)\nfunc main() { fmt.Println(lib.F()); lib.G() }\n' > "$M/cmd/main.go"
printf 'package lib\nfunc F() int { return 1 }\nfunc G() int { return F() + F() }\n' > "$M/lib/f.go"
init_repo "$M"
cat > "$WORK/task-multi.md" <<'TASK'
Update `src/a.rs`, `src/b/mod.rs::helper`, `web/a.ts`, `web/b.ts`, `web/c.tsx`, `py/pkg/m.py`, `cmd/main.go`, `lib/f.go` and `src/lib.rs`. Also `nonexistent` and `helper` ambiguous.
TASK
plan_pair multi "$M" "$WORK/task-multi.md"

# 2. Contract node + dependencies (hub imported by clusters), with --apply.
D="$WORK/deps"
mkdir -p "$D"
printf 'export function h(x: number): number { return x + 1; }\n' > "$D/hub.ts"
for c in 1 2 3 4; do
  printf "import { h } from './hub';\nimport { b%s } from './b%s';\nexport function a%s(x: number): number { return h(x) + b%s(x) + b%s(x); }\n" "$c" "$c" "$c" "$c" "$c" > "$D/a$c.ts"
  printf "import { h } from './hub';\nimport { a%s } from './a%s';\nexport function b%s(x: number): number { return h(x) + a%s(x) + a%s(x); }\n" "$c" "$c" "$c" "$c" "$c" > "$D/b$c.ts"
done
printf 'export const alone = 1;\n' > "$D/other.ts"
init_repo "$D"
cat > "$WORK/task-deps.md" <<'TASK'
Change `hub.ts`, `a1.ts`, `a2.ts`, `a3.ts`, `a4.ts`, and `other.ts`.
TASK
plan_pair deps "$D" "$WORK/task-deps.md"
cp -a "$D" "$WORK/deps-r"; cp -a "$D" "$WORK/deps-b"
(cd "$WORK/deps-r" && GRAFT_HOME="$WORK/hr-deps" "$RUST" init >/dev/null 2>&1 && GRAFT_HOME="$WORK/hr-deps" "$RUST" plan --apply "$WORK/task-deps.md" > "$WORK/apply-r.txt" 2>/dev/null)
(cd "$WORK/deps-b" && GRAFT_HOME="$WORK/hb-deps" "$BLOOD" init >/dev/null 2>&1 && GRAFT_HOME="$WORK/hb-deps" "$BLOOD" plan --apply "$WORK/task-deps.md" > "$WORK/apply-b.txt" 2>/dev/null)
check "deps plan --apply" "$WORK/apply-r.txt" "$WORK/apply-b.txt"
(cd "$WORK/deps-r" && GRAFT_HOME="$WORK/hr-deps" "$RUST" claims > "$WORK/claims-r.txt" 2>/dev/null)
(cd "$WORK/deps-b" && GRAFT_HOME="$WORK/hb-deps" "$BLOOD" claims > "$WORK/claims-b.txt" 2>/dev/null)
check "deps claims text" "$WORK/claims-r.txt" "$WORK/claims-b.txt"

# 3. Radar source fixture (10k files, many symbols, ambiguous leaves).
if [ -f "$ROOT/bloodgraft/gen_radar_fixture.py" ]; then
  python3 "$ROOT/bloodgraft/gen_radar_fixture.py" "$WORK/radar" 10000 1 >/dev/null 2>&1
  cat > "$WORK/task-radar.md" <<'TASK'
Change `src/d00000` and `src/d00010/m000505.py::f1` and `f0` (ambiguous) plus `src/d00050/m000701.ts`, `src/d00090`. Write `src/d00100/new.rs`.
TASK
  plan_pair radar "$WORK/radar" "$WORK/task-radar.md"
fi

# 4. Plain tree fixture (empty code graph) via graft-bench.
if [ -x "$ROOT/target/release/graft-bench" ]; then
  "$ROOT/target/release/graft-bench" fixture tree-10k "$WORK/tree" >/dev/null 2>&1
  TR="$WORK/tree/tree-10k"
  printf 'Change `nope` and `also/missing.ts`.\n' > "$WORK/task-tree.md"
  plan_pair tree "$TR" "$WORK/task-tree.md"
fi

echo "sched parity: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
