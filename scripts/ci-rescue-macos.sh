#!/usr/bin/env bash
# Reruns a CI run whose only failures were jobs GitHub never started, so a
# capacity hiccup on the hosted macOS pool costs one attempt instead of a
# blocked merge (KHA-1 / GRAF-23).
#
#   scripts/ci-rescue-macos.sh <run-id> [--dry-run] [--max-attempts N]
#                                         [--max-age-hours N]
#
# A run is rerun only when every failed or cancelled job in it reported
# "The job was not acquired by Runner of type hosted", the run is at most
# --max-age-hours old, the pull request is still open at the same head commit
# the run tested, and the run has been attempted fewer than --max-attempts
# times. Anything else — a real test failure, a run superseded by a newer
# push, a run out of attempts — is left alone and reported.
#
# Needs GH_TOKEN with actions:write on the repository. Exits 0 whenever it
# leaves the run alone, so it is safe to run against every finished run.
set -euo pipefail

repo=${GITHUB_REPOSITORY:-404khai/graft}
api=${GRAFT_CI_API:-repos/$repo}
run_id=${1:?usage: $0 <run-id> [--dry-run] [--max-attempts N] [--max-age-hours N]}
shift

max_attempts=3
max_age_hours=24
dry_run=0
while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) dry_run=1 ;;
        --max-attempts) max_attempts=${2:?--max-attempts needs a number}; shift ;;
        --max-age-hours) max_age_hours=${2:?--max-age-hours needs a number}; shift ;;
        *) echo "ci-rescue: unknown argument: $1" >&2; exit 2 ;;
    esac
    shift
done

say() { printf 'ci-rescue: %s\n' "$*" >&2; }
leave() { say "$*"; say "leaving run $run_id alone"; exit 0; }

gh_api() { gh api "$@"; }

run=$(gh_api "$api/actions/runs/$run_id" \
    --jq '[.conclusion, .status, (.run_attempt|tostring), .created_at,
           (.head_branch // ""), .head_sha,
           (.pull_requests[0].number // "" | tostring),
           (.pull_requests[0].head.sha // "")] | @tsv')
IFS=$'\t' read -r conclusion status attempt created_at branch head_sha pr_number pr_head <<<"$run"

case "$conclusion" in
    failure | cancelled) ;;
    *) leave "run $run_id is $conclusion, not a failure" ;;
esac
[ "$status" = "completed" ] || leave "run $run_id is still $status"

# Every failed or cancelled job must have died for want of a runner.
jobs=$(gh_api "$api/actions/runs/$run_id/jobs?per_page=100" --paginate \
    --jq '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | [.id, .name, .conclusion] | @tsv')
if [ -z "$jobs" ]; then
    leave "run $run_id has no failed jobs"
fi

retryable=0
blocked=""
superseded=""
while IFS=$'\t' read -r job_id job_name _; do
    [ -n "$job_id" ] || continue
    notes=$(gh_api "$api/check-runs/$job_id/annotations" --jq '[.[].message] | join("\n")' || true)
    if printf '%s' "$notes" | grep -q 'not acquired by Runner of type hosted'; then
        retryable=$((retryable + 1))
    elif printf '%s' "$notes" | grep -Eq 'higher priority waiting request|was canceled by'; then
        # Our own concurrency group or a person superseded this job; rerunning
        # it would compete with the run that replaced it.
        superseded="$superseded $job_name;"
    else
        blocked="$blocked $job_name;"
    fi
done <<<"$jobs"

if [ -n "$superseded" ]; then
    leave "run $run_id was superseded:$superseded"
fi
if [ -n "$blocked" ]; then
    leave "run $run_id has jobs that failed on their own:$blocked"
fi

if [ "$attempt" -ge "$max_attempts" ]; then
    leave "run $run_id was already attempted $attempt times (limit $max_attempts)"
fi

age_hours=$((($(date -u +%s) - $(date -u -d "$created_at" +%s)) / 3600))
if [ "$age_hours" -ge "$max_age_hours" ]; then
    leave "run $run_id started ${age_hours}h ago (limit ${max_age_hours}h)"
fi

# Never resurrect a run the repository has moved past: its results could not
# satisfy the pull request or branch it was opened for.
if [ -n "$pr_number" ]; then
    pr=$(gh_api "$api/pulls/$pr_number" --jq '[.state, .head.sha] | @tsv')
    IFS=$'\t' read -r pr_state current_head <<<"$pr"
    if [ "$pr_state" != "open" ]; then
        leave "pull request $pr_number is $pr_state"
    fi
    if [ "$current_head" != "$pr_head" ] || [ "$current_head" != "$head_sha" ]; then
        leave "pull request $pr_number moved on (head ${current_head:0:12}, run tested ${head_sha:0:12})"
    fi
elif [ -n "$branch" ]; then
    current_head=$(gh_api "$api/git/ref/heads/$branch" --jq '.object.sha')
    if [ "$current_head" != "$head_sha" ]; then
        leave "branch $branch moved on (head ${current_head:0:12}, run tested ${head_sha:0:12})"
    fi
fi

if [ "$dry_run" = "1" ]; then
    say "would rerun $retryable job(s) of run $run_id whose runners were never provisioned"
    exit 0
fi

gh_api -X POST "$api/actions/runs/$run_id/rerun-failed-jobs" >/dev/null
say "reran $retryable job(s) of run $run_id: their runners were never provisioned"
