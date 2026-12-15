#!/usr/bin/env bash
# Tests scripts/ci-rescue-macos.sh against recorded GitHub API shapes with a
# stub `gh` on PATH, so the decision to rerun a run is covered without
# spending macOS runner slots.
#
#   scripts/test-ci-rescue-macos.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
script=$root/scripts/ci-rescue-macos.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/fixtures"

# Prints "let me see" style output: the stub applies --jq like gh does.
cat >"$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "api" ] || { echo "stub gh: unsupported: $*" >&2; exit 1; }
shift
method=GET
if [ "${1:-}" = "-X" ]; then method=$2; shift 2; fi
path=$1
shift
jqexpr='.'
for arg in "$@"; do
    case "$arg" in
        --paginate) ;;
        -*) ;;
        *) jqexpr=$arg ;;
    esac
done
if [ "$method" = "POST" ]; then
    printf 'POST %s\n' "$path" >>"$STUB_LOG"
    exit 0
fi
name=$(printf '%s' "${path%%\?*}" | tr '/' '_')
printf 'GET %s\n' "$path" >>"$STUB_LOG"
if [ ! -f "$STUB_FIXTURES/$name.json" ]; then
    echo "stub gh: no fixture for $path" >&2
    exit 1
fi
jq -r "$jqexpr" "$STUB_FIXTURES/$name.json"
STUB
chmod +x "$work/bin/gh"

fixture() { # fixture <path> <json>
    printf '%s\n' "$2" >"$work/fixtures/$(printf '%s' "$1" | tr '/' '_').json"
}
capacity='Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.\nThe job was not acquired by Runner of type hosted even after multiple attempts'

# One run whose only failure was an unprovisioned runner, on an open PR at
# the tested commit.
healthy() {
    fixture repos_404khai_graft_actions_runs_4711 \
        '{"conclusion":"failure","status":"completed","run_attempt":1,"created_at":"2026-12-16T00:00:00Z","event":"pull_request","head_branch":"feat/x","head_sha":"run-head","pull_requests":[{"number":7,"head":{"sha":"run-head"}}]}'
    fixture repos_404khai_graft_actions_runs_4711_jobs \
        '{"jobs":[{"id":900,"name":"nfs tests (macos)","conclusion":"cancelled"},{"id":901,"name":"test (macos-latest)","conclusion":"failure"}]}'
    fixture repos_404khai_graft_check-runs_900_annotations \
        "[{\"message\":\"$capacity\"}]"
    fixture repos_404khai_graft_check-runs_901_annotations \
        "[{\"message\":\"$capacity\"}]"
    fixture repos_404khai_graft_pulls_7 '{"state":"open","head":{"sha":"run-head"}}'
}

run_case() { # run_case <name> <expected-exit> <expected-stdout-substring> [args...]
    name=$1 expect=$2 want=$3
    shift 3
    : >"$work/log"
    set +e
    out=$(PATH="$work/bin:$PATH" STUB_LOG="$work/log" STUB_FIXTURES="$work/fixtures" \
        bash "$script" "$@" 2>&1)
    code=$?
    set -e
    if [ "$code" -ne "$expect" ]; then
        printf 'FAIL %s: exit %s, wanted %s\n%s\n' "$name" "$code" "$expect" "$out"
        exit 1
    fi
    if ! printf '%s' "$out" | grep -qF "$want"; then
        printf 'FAIL %s: output lacked %q\n%s\n' "$name" "$want" "$out"
        exit 1
    fi
    printf 'ok %s\n' "$name"
}

healthy
run_case "reruns a capacity-only failure" 0 "reran 2 job(s) of run 4711" 4711
grep -qx 'POST repos/404khai/graft/actions/runs/4711/rerun-failed-jobs' "$work/log" ||
    { echo "FAIL rerun: no POST to rerun-failed-jobs"; exit 1; }

healthy
run_case "dry run reports and does not rerun" 0 "would rerun 2 job(s)" 4711 --dry-run
if grep -q '^POST' "$work/log"; then echo "FAIL dry run: sent a POST"; exit 1; fi

# A real test failure keeps the run alone even next to capacity cancellations.
healthy
fixture repos_404khai_graft_check-runs_900_annotations \
    '[{"message":"Process completed with exit code 101."}]'
run_case "leaves a real failure alone" 0 "failed on their own: nfs tests (macos);" 4711
if grep -q '^POST' "$work/log"; then echo "FAIL real failure: sent a POST"; exit 1; fi

# A job our own concurrency group replaced is not a capacity failure.
healthy
fixture repos_404khai_graft_check-runs_900_annotations \
    '[{"message":"Canceling since a higher priority waiting request for ci-refs/pull/9/merge exists"}]'
run_case "leaves a superseded job alone" 0 "was superseded: nfs tests (macos);" 4711
if grep -q '^POST' "$work/log"; then echo "FAIL superseded: sent a POST"; exit 1; fi

# A newer push moved the pull request off the tested commit.
healthy
fixture repos_404khai_graft_pulls_7 '{"state":"open","head":{"sha":"newer-head"}}'
run_case "leaves a superseded run alone" 0 "moved on" 4711

# A closed pull request is never resurrected.
healthy
fixture repos_404khai_graft_pulls_7 '{"state":"closed","head":{"sha":"run-head"}}'
run_case "leaves a closed pull request alone" 0 "is closed" 4711

# Attempts are bounded.
healthy
fixture repos_404khai_graft_actions_runs_4711 \
    '{"conclusion":"failure","status":"completed","run_attempt":3,"created_at":"2026-12-16T00:00:00Z","event":"pull_request","head_branch":"feat/x","head_sha":"run-head","pull_requests":[{"number":7,"head":{"sha":"run-head"}}]}'
run_case "stops at the attempt limit" 0 "already attempted 3 times" 4711

# Old runs are left to history.
healthy
fixture repos_404khai_graft_actions_runs_4711 \
    '{"conclusion":"failure","status":"completed","run_attempt":1,"created_at":"2026-12-01T00:00:00Z","event":"pull_request","head_branch":"feat/x","head_sha":"run-head","pull_requests":[{"number":7,"head":{"sha":"run-head"}}]}'
run_case "leaves old runs alone" 0 "started " 4711 --max-age-hours 24

# A successful run is not a failure at all.
healthy
fixture repos_404khai_graft_actions_runs_4711 \
    '{"conclusion":"success","status":"completed","run_attempt":1,"created_at":"2026-12-16T00:00:00Z","event":"pull_request","head_branch":"feat/x","head_sha":"run-head","pull_requests":[{"number":7,"head":{"sha":"run-head"}}]}'
run_case "ignores a successful run" 0 "not a failure" 4711

echo "ci-rescue: all cases passed"
