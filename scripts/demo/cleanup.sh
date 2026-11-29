#!/usr/bin/env bash
# Off camera. Removes every graft, the worktrees, the demo repo and GRAFT_HOME.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$DEMO" 2>/dev/null && for g in $(graft ls --json 2>/dev/null | jq -r '.grafts[].name'); do
  graft prune "$g" --force --wait >/dev/null
done
graft daemon stop >/dev/null 2>&1 || true
rm -rf "$WT" "$DEMO" "$GRAFT_HOME"
echo "cleaned up"
