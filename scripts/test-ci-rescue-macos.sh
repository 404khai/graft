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
    # A hook lets a fixture react to a POST (a cancel changes the run's status),
    # which is how the requeue that follows a cancel is covered.
    if [ -n "${STUB_HOOK:-}" ] && [ -x "$STUB_HOOK" ]; then "$STUB_HOOK" "$path"; fi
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

# Fixture timestamps are relative to now: a date written into a fixture
# ages past the script's own limits and turns this test red a day later (#165).
minutes_ago() { date -u -d "-$1 min" +%Y-%m-%dT%H:%M:%SZ; }

# One run whose only failure was an unprovisioned runner, on an open PR at
# the tested commit.
healthy() {
    fixture repos_404khai_graft_actions_runs_4711 \
        "{\"conclusion\":\"failure\",\"status\":\"completed\",\"run_attempt\":1,\"created_at\":\"$(minutes_ago 30)\",\"event\":\"pull_request\",\"head_branch\":\"feat/x\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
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
    if ! grep -qF "$want" <<<"$out"; then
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
    "{\"conclusion\":\"failure\",\"status\":\"completed\",\"run_attempt\":3,\"created_at\":\"$(minutes_ago 30)\",\"event\":\"pull_request\",\"head_branch\":\"feat/x\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
run_case "stops at the attempt limit" 0 "already attempted 3 times" 4711

# Old runs are left to history.
healthy
fixture repos_404khai_graft_actions_runs_4711 \
    "{\"conclusion\":\"failure\",\"status\":\"completed\",\"run_attempt\":1,\"created_at\":\"$(minutes_ago 3000)\",\"event\":\"pull_request\",\"head_branch\":\"feat/x\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
run_case "leaves old runs alone" 0 "started " 4711 --max-age-hours 24

# A successful run is not a failure at all.
healthy
fixture repos_404khai_graft_actions_runs_4711 \
    "{\"conclusion\":\"success\",\"status\":\"completed\",\"run_attempt\":1,\"created_at\":\"$(minutes_ago 30)\",\"event\":\"pull_request\",\"head_branch\":\"feat/x\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
run_case "ignores a successful run" 0 "not a failure" 4711


# --- a run still open with its macOS jobs queued and never started ----------
#
# GitHub will not rerun one job of a live run ("The workflow run containing
# this job is already running"), so the rescue cancels the run and reruns its
# failed jobs, which requeues the never-started macOS jobs alone.


cat >"$work/on-cancel" <<'HOOK'
#!/usr/bin/env bash
# After a cancel the run is completed/cancelled and its queued jobs cancelled.
set -euo pipefail
q=$STUB_FIXTURES
# A cancel completes the run; a rerun of its failed jobs starts attempt 2.
case "${1##*/}" in
    cancel) ;;
    rerun-failed-jobs)
        f=$STUB_FIXTURES/repos_404khai_graft_actions_runs_4800.json
        sed -e 's/"run_attempt":1/"run_attempt":2/' "$f" >"$f.new"
        mv "$f.new" "$f"
        exit 0
        ;;
    *) exit 0 ;;
esac
f=$q/repos_404khai_graft_actions_runs_4800.json
sed -e 's/"status":"in_progress"/"status":"completed"/' \
    -e 's/"conclusion":null/"conclusion":"cancelled"/' "$f" >"$f.new"
mv "$f.new" "$f"
sed -e 's/"status":"queued"/"status":"completed","conclusion":"cancelled"/g' \
    "$q/repos_404khai_graft_actions_runs_4800_jobs.json" >"$q/jobs.new"
mv "$q/jobs.new" "$q/repos_404khai_graft_actions_runs_4800_jobs.json"
HOOK
chmod +x "$work/on-cancel"

# A run waiting on macOS runners: every Linux job green, both macOS jobs
# queued since the run started.
queued() { # queued [--attempt N] [--queued-minutes N]
    attempt=1 qmin=40
    while [ $# -gt 0 ]; do
        case "$1" in
            --attempt) attempt=$2; shift ;;
            --queued-minutes) qmin=$2; shift ;;
        esac
        shift
    done
    created=$(minutes_ago "$qmin")
    fixture repos_404khai_graft_actions_runs_4800 \
        "{\"conclusion\":null,\"status\":\"in_progress\",\"run_attempt\":$attempt,\"created_at\":\"$created\",\"event\":\"pull_request\",\"head_branch\":\"feat/y\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
    fixture repos_404khai_graft_actions_runs_4800_jobs \
        "{\"jobs\":[{\"id\":950,\"name\":\"fmt\",\"status\":\"completed\",\"conclusion\":\"success\",\"created_at\":\"$created\",\"labels\":[\"ubuntu-latest\"]},{\"id\":951,\"name\":\"test (macos-latest)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$created\",\"labels\":[\"macos-latest\"]},{\"id\":952,\"name\":\"nfs tests (macos)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$created\",\"labels\":[\"macos-latest\"]}]}"
    # The run list answers both "is there a newer CI run on this commit" and
    # the sweep's "which CI runs are still waiting".
    fixture repos_404khai_graft_actions_runs '{"workflow_runs":[{"id":4800,"name":"CI"}]}'
    fixture repos_404khai_graft_pulls_7 '{"state":"open","head":{"sha":"run-head"}}'
}

# Runs the script with the cancel hook armed.
run_stuck_case() { # run_stuck_case <name> <expected-stdout-substring> [args...]
    name=$1 want=$2
    shift 2
    : >"$work/log"
    set +e
    out=$(PATH="$work/bin:$PATH" STUB_LOG="$work/log" STUB_FIXTURES="$work/fixtures" \
        STUB_HOOK="$work/on-cancel" CI_RESCUE_POLL_SECONDS=0 bash "$script" "$@" 2>&1)
    code=$?
    set -e
    if [ "$code" -ne 0 ]; then
        printf 'FAIL %s: exit %s\n%s\n' "$name" "$code" "$out"
        exit 1
    fi
    if ! grep -qF "$want" <<<"$out"; then
        printf 'FAIL %s: output lacked %q\n%s\n' "$name" "$want" "$out"
        exit 1
    fi
    printf 'ok %s\n' "$name"
}

queued
run_stuck_case "requeues a run whose macOS jobs never started" "requeued the macOS jobs of run 4800 after a 40m queue wait (attempt 2)" 4800 --stuck
grep -qx 'POST repos/404khai/graft/actions/runs/4800/cancel' "$work/log" ||
    { echo "FAIL stuck queue: no POST to cancel"; exit 1; }
grep -qx 'POST repos/404khai/graft/actions/runs/4800/rerun-failed-jobs' "$work/log" ||
    { echo "FAIL stuck queue: no POST to rerun failed jobs"; exit 1; }

queued
run_stuck_case "dry run reports a stuck queue and cancels nothing" "would cancel and requeue run 4800" 4800 --stuck --dry-run
if grep -q '^POST' "$work/log"; then echo "FAIL stuck dry run: sent a POST"; exit 1; fi

# One macOS job started and the other is still queued: the started one must
# never be stopped to rush the other.
queued
fixture repos_404khai_graft_actions_runs_4800_jobs \
    "{\"jobs\":[{\"id\":951,\"name\":\"test (macos-latest)\",\"status\":\"in_progress\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"macos-latest\"]},{\"id\":952,\"name\":\"nfs tests (macos)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"macos-latest\"]}]}"
run_stuck_case "leaves a run that has already started a macOS job alone" "has a job that is already running: test (macos-latest);" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL started job: sent a POST"; exit 1; fi

# A queued job younger than the threshold is left to GitHub.
queued --queued-minutes 5
run_stuck_case "leaves a short queue alone" "inside its 30m queue allowance: test (macos-latest)(5m);" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL short queue: sent a POST"; exit 1; fi

# The wait doubles per attempt: 40 minutes is inside the second attempt's hour.
queued --attempt 2
run_stuck_case "backs off after one requeue" "inside its 60m queue allowance:" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL backoff: sent a POST"; exit 1; fi

# Attempts are bounded.
queued --attempt 3
run_stuck_case "stops a stuck run at the attempt limit" "already attempted 3 times" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL stuck attempt limit: sent a POST"; exit 1; fi

# A newer push moved the pull request off the tested commit.
queued
fixture repos_404khai_graft_pulls_7 '{"state":"open","head":{"sha":"newer-head"}}'
run_stuck_case "leaves a stuck run whose head moved" "moved on" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL stuck head moved: sent a POST"; exit 1; fi

# A newer CI run on the same commit owns it (a rerun, or a duplicate trigger).
queued
fixture repos_404khai_graft_actions_runs '{"workflow_runs":[{"id":4800,"name":"CI"},{"id":4801,"name":"CI"}]}'
run_stuck_case "leaves a stuck run a newer run superseded" "was superseded by a newer CI run" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL stuck superseded: sent a POST"; exit 1; fi

# A Linux job queued for the same time is a different incident.
queued
fixture repos_404khai_graft_actions_runs_4800_jobs \
    "{\"jobs\":[{\"id\":950,\"name\":\"fuse tests (linux)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"ubuntu-latest\"]},{\"id\":951,\"name\":\"test (macos-latest)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"macos-latest\"]}]}"
run_stuck_case "leaves a run whose Linux job is stuck too" "has jobs waiting for another reason:" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL linux stuck: sent a POST"; exit 1; fi

# A job that failed on its own is never papered over by a requeue.
queued
fixture repos_404khai_graft_actions_runs_4800_jobs \
    "{\"jobs\":[{\"id\":950,\"name\":\"test (ubuntu-latest)\",\"status\":\"completed\",\"conclusion\":\"failure\",\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"ubuntu-latest\"]},{\"id\":951,\"name\":\"test (macos-latest)\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"macos-latest\"]}]}"
run_stuck_case "does not requeue over a real failure" "has jobs waiting for another reason:" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL real failure: sent a POST"; exit 1; fi

# A finished run is not waiting for a runner; the completed-run path owns it.
queued
fixture repos_404khai_graft_actions_runs_4800 \
    "{\"conclusion\":\"success\",\"status\":\"completed\",\"run_attempt\":1,\"created_at\":\"$(minutes_ago 30)\",\"head_branch\":\"feat/y\",\"head_sha\":\"run-head\",\"pull_requests\":[{\"number\":7,\"head\":{\"sha\":\"run-head\"}}]}"
run_stuck_case "leaves a finished run to the rerun path" "not waiting for a runner" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL finished run: sent a POST"; exit 1; fi

# A run whose only queued macOS job never gates a merge is not worth a
# requeue: nothing a pull request waits on is stuck.
queued
fixture repos_404khai_graft_actions_runs_4800_jobs \
    "{\"jobs\":[{\"id\":950,\"name\":\"fmt\",\"status\":\"completed\",\"conclusion\":\"success\",\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"ubuntu-latest\"]},{\"id\":953,\"name\":\"Homebrew formula audit\",\"status\":\"queued\",\"conclusion\":null,\"created_at\":\"$(minutes_ago 40)\",\"labels\":[\"macos-latest\"]}]}"
run_stuck_case "leaves a queue of non-gating macOS jobs alone" "has no gating macOS job queued" 4800 --stuck
if grep -q '^POST' "$work/log"; then echo "FAIL non-gating queue: sent a POST"; exit 1; fi

# A rerun GitHub accepts but does not turn into a new attempt requeued nothing,
# and saying so is better than reporting success.
cat >"$work/on-cancel-only" <<'HOOK'
#!/usr/bin/env bash
set -euo pipefail
q=$STUB_FIXTURES
[ "${1##*/}" = "cancel" ] || exit 0
f=$q/repos_404khai_graft_actions_runs_4800.json
sed -e 's/"status":"in_progress"/"status":"completed"/' \
    -e 's/"conclusion":null/"conclusion":"cancelled"/' "$f" >"$f.new"
mv "$f.new" "$f"
HOOK
chmod +x "$work/on-cancel-only"
queued
: >"$work/log"
set +e
out=$(PATH="$work/bin:$PATH" STUB_LOG="$work/log" STUB_FIXTURES="$work/fixtures" \
    STUB_HOOK="$work/on-cancel-only" CI_RESCUE_POLL_SECONDS=0 bash "$script" 4800 --stuck 2>&1)
code=$?
set -e
if [ "$code" -ne 0 ] || ! grep -qF "attempt count stayed at 1" <<<"$out"; then
    printf 'FAIL rerun without a new attempt: exit %s\n%s\n' "$code" "$out"
    exit 1
fi
printf 'ok %s\n' "reports a rerun that did not start a new attempt"

# The sweep finds the stuck run by itself and requeues it.
queued
run_stuck_case "sweeps waiting runs and requeues the stuck one" "acted on 1" --sweep
grep -qx 'POST repos/404khai/graft/actions/runs/4800/rerun-failed-jobs' "$work/log" ||
    { echo "FAIL sweep: no POST to rerun-failed-jobs"; exit 1; }

# A sweep with nothing stuck is quiet.
queued --queued-minutes 1
run_stuck_case "sweeps and leaves a healthy queue alone" "acted on 0" --sweep
if grep -q '^POST' "$work/log"; then echo "FAIL quiet sweep: sent a POST"; exit 1; fi

echo "ci-rescue: all cases passed"
