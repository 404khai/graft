#!/usr/bin/env bash
# Off camera. Builds the demo Root, warms the layer cache, and pre-builds
# 16 git worktrees (each with its own npm ci) for the disk comparison.
set -euo pipefail
source "$(dirname "$0")/env.sh"
command -v graft >/dev/null && graft --version
node --version >/dev/null || { echo "node is broken: fix it first (brew reinstall node)"; exit 1; }

rm -rf "$DEMO" "$WT" "$GRAFT_HOME"; mkdir -p "$DEMO/src" "$WT"
cd "$DEMO"; git init -q -b main
git config user.name "Graft Demo"; git config user.email demo@graft.invalid

cat > package.json <<'J'
{ "name": "shop", "version": "1.0.0", "private": true, "type": "module",
  "scripts": { "test": "node --test" } }
J
cat > src/pricing.ts <<'T'
export function applyDiscount(price: number, pct: number): number {
  return price - price * (pct / 100);
}

export function addTax(price: number, rate: number): number {
  return price * (1 + rate);
}
T
cat > src/pricing.test.ts <<'T'
import { test } from "node:test";
import assert from "node:assert";
import { applyDiscount } from "./pricing.ts";
test("discount", () => assert.strictEqual(applyDiscount(100, 10), 90));
T
printf 'node_modules/\n' > .gitignore
cat > graft.toml <<'T'
[[layer]]
path = "node_modules"
inputs = ["package.json", "package-lock.json"]
build = "npm ci --no-audit --no-fund --loglevel=error"
T
# Real-world weight: ~200 MB of node_modules.
npm install --no-audit --no-fund --loglevel=error \
  typescript vite vitest eslint @types/node prettier date-fns lodash >/dev/null
git add -A; git commit -qm "shop: pricing module"

graft init >/dev/null
graft trust >/dev/null
# Warm the layer cache so on-camera creates never run npm.
graft new warm >/dev/null 2>&1; graft prune warm --force --wait >/dev/null

for i in $(seq -w 1 16); do
  git worktree add -q --detach "$WT/wt-$i"
  (cd "$WT/wt-$i" && npm ci --no-audit --no-fund --loglevel=error >/dev/null)
done
echo "ready: $(du -sh "$DEMO/node_modules" | cut -f1) node_modules, 16 worktrees in $WT"
