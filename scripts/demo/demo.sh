# On camera. Paste one block at a time after: source ./env.sh

# 2. sixteen agents, sixteen grafts
time (for i in $(seq -w 1 16); do graft new agent-$i >/dev/null; done)

# 3. disk: grafts vs the same 16 git worktrees
echo "grafts:    $(graft ls --json | jq -r '[.grafts[].disk_bytes]|add/1048576|.*10|round/10') MB  (+ $(du -sh "$GRAFT_HOME"/roots/*/layers | cut -f1) shared node_modules, once)"; echo "worktrees: $(du -sh "$WT" | cut -f1)"

# 4. two agents edit the same function
sed -i '' 's|return price - price \* (pct / 100);|return Math.max(0, price - price * (pct / 100));|' "$(graft path agent-01)/src/pricing.ts"
sed -i '' 's|return price - price \* (pct / 100);|return Math.round(price * (1 - pct / 100));|' "$(graft path agent-02)/src/pricing.ts"
graft radar | grep -v '^note'

# 5. land one through the test gate
graft integrate agent-01 --test "node --test" -m "fix(pricing): never discount below zero" --update-checkout
git log --oneline -2
