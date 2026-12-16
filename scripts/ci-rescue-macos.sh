#!/usr/bin/env bash
# Keeps the contended hosted macOS pool costing one attempt instead of a
# blocked merge (KHA-1 / GRAF-23), in the two ways it fails:
#
#   * a run that ended because GitHub never gave its macOS jobs a runner
#     ("The job was not acquired by Runner of type hosted");
#   * a run that is still open hours later with its macOS jobs queued and
#     never started, while every Linux job has finished green.
#
#   scripts/ci-rescue-macos.sh <run-id> [--dry-run] [--max-attempts N]
#                                        [--max-age-hours N]
#   scripts/ci-rescue-macos.sh <run-id> --stuck [--queue-minutes N]
#                                        [--max-attempts N] [--max-age-hours N]
#                                        [--dry-run]
#   scripts/ci-rescue-macos.sh --sweep [--queue-minutes N] [--max-attempts N]
#                                        [--max-age-hours N] [--max-runs N]
#                                        [--dry-run]
#
# A finished run is rerun only when every failed or cancelled job in it
# reported "The job was not acquired by Runner of type hosted". A live run is
# cancelled and requeued only when every one of its unfinished jobs is a macOS
# job that has sat queued for at least --queue-minutes per attempt, every
# finished job succeeded or was skipped, and nothing else is wrong with it.
# GitHub refuses to rerun a single job while its run is live (403, "The
# workflow run containing this job is already running"), so the cancel and
# rerun is the whole run's: the green Linux jobs are not repeated, only the
# never-started macOS jobs are requeued.
#
# Both paths refuse a run that is at most --max-age-hours old no longer, that
# has been attempted --max-attempts times, whose pull request closed or whose
# head moved, or that a newer run on the same commit superseded. Between
# attempts the wait doubles (--queue-minutes per attempt), so a requeue that
# lands at the back of the queue does not spend the attempt budget in a loop.
#
# --sweep asks GitHub for the CI runs it still considers queued or in progress,
# oldest id first, and applies the live-run decision to each of them. It is
# what the schedule in .github/workflows/ci-rescue.yml runs.
#
# Needs GH_TOKEN with actions:write on the repository. Exits 0 whenever it
# leaves a run alone, so it is safe to run against any run.
set -euo pipefail

repo=${GITHUB_REPOSITORY:-404khai/graft}
api=${GRAFT_CI_API:-repos/$repo}

mode=rescue
run_id=""
max_attempts=3
max_age_hours=24
queue_minutes=30
max_runs=40
poll_seconds=${CI_RESCUE_POLL_SECONDS:-5}
cancel_wait_seconds=${CI_RESCUE_CANCEL_WAIT_SECONDS:-120}
# Jobs that never gate a merge (AGENTS.md §6). A run whose only unfinished
# jobs are these has nothing queued that blocks a pull request, so it is left
# to GitHub even when they wait a long time.
non_gating=${CI_RESCUE_NON_GATING:-Homebrew formula audit,install script (macos-latest)}
dry_run=0

usage() { echo "usage: $0 (<run-id> [--stuck] | --sweep) [options]" >&2; exit 2; }

while [ $# -gt 0 ]; do
    case "$1" in
        --sweep) mode=sweep ;;
        --stuck) mode=stuck ;;
        --dry-run) dry_run=1 ;;
        --max-attempts) max_attempts=${2:?--max-attempts needs a number}; shift ;;
        --max-age-hours) max_age_hours=${2:?--max-age-hours needs a number}; shift ;;
        --queue-minutes) queue_minutes=${2:?--queue-minutes needs a number}; shift ;;
        --max-runs) max_runs=${2:?--max-runs needs a number}; shift ;;
        -*) echo "ci-rescue: unknown argument: $1" >&2; usage ;;
        *)
            if [ -n "$run_id" ]; then usage; fi
            run_id=$1
            ;;
    esac
    shift
done

if [ "$mode" = "sweep" ]; then
    [ -z "$run_id" ] || usage
else
    [ -n "$run_id" ] || usage
    case "$run_id" in
        '' | *[!0-9]*) echo "ci-rescue: run id must be numeric: $run_id" >&2; exit 2 ;;
    esac
fi

say() { printf 'ci-rescue: %s\n' "$*" >&2; }

gating() { # gating <job-name>: false for a job that never blocks a merge
    local name=$1 pattern
    local IFS=,
    for pattern in $non_gating; do
        [ "$name" = "$pattern" ] && return 1
    done
    return 0
}
leave() { say "$*"; say "leaving run $run_id alone"; }

gh_api() { gh api "$@"; }

now() { date -u +%s; }
epoch() { date -u -d "$1" +%s; }

# Sets run_conclusion, run_status, run_attempt, run_created, run_branch,
# run_head, run_pr and run_pr_head for <run-id>.
read_run() {
    local fields
    # Fields are joined with a unit separator: a tab would let bash read
    # collapse the empty ones (a live run has no conclusion yet).
    fields=$(gh_api "$api/actions/runs/$1" --jq \
        '[.conclusion // "", .status, (.run_attempt | tostring), .created_at,
          (.head_branch // ""), .head_sha,
          ((.pull_requests[0].number // "") | tostring),
          (.pull_requests[0].head.sha // "")] | map(tostring) | join("\u001f")')
    IFS=$'\x1f' read -r run_conclusion run_status run_attempt run_created run_branch run_head run_pr run_pr_head <<<"$fields"
}

# Fails, with a reason, when the run no longer matches its pull request or
# branch: its results could not satisfy either.
target_unchanged() {
    if [ -n "$run_pr" ]; then
        local fields pr_state current_head
        fields=$(gh_api "$api/pulls/$run_pr" --jq '[.state, .head.sha] | @tsv')
        IFS=$'\t' read -r pr_state current_head <<<"$fields"
        [ "$pr_state" = "open" ] || { say "pull request $run_pr is $pr_state"; return 1; }
        if [ "$current_head" != "$run_pr_head" ] || [ "$current_head" != "$run_head" ]; then
            say "pull request $run_pr moved on (head ${current_head:0:12}, run tested ${run_head:0:12})"
            return 1
        fi
    elif [ -n "$run_branch" ]; then
        local current_head
        current_head=$(gh_api "$api/git/ref/heads/$run_branch" --jq '.object.sha' 2>/dev/null || true)
        if [ -n "$current_head" ] && [ "$current_head" != "$run_head" ]; then
            say "branch $run_branch moved on (head ${current_head:0:12}, run tested ${run_head:0:12})"
            return 1
        fi
    fi
    return 0
}

# Fails, with a reason, when a newer CI run already owns this commit.
not_superseded() {
    local newer
    newer=$(gh_api "$api/actions/runs?head_sha=$run_head&per_page=20" \
        --jq '.workflow_runs[] | [.id, .name] | @tsv' |
        awk -v me="$run_id" '$2 == "CI" && $1 + 0 > me + 0' | wc -l || true)
    if [ "${newer// /}" -gt 0 ]; then
        say "run $run_id was superseded by a newer CI run on ${run_head:0:12}"
        return 1
    fi
    return 0
}

attempt_limit_reached() {
    [ "$run_attempt" -ge "$max_attempts" ] || return 1
    say "run $run_id was already attempted $run_attempt times (limit $max_attempts)"
}

too_old() {
    local age_hours
    age_hours=$((($(now) - $(epoch "$run_created")) / 3600))
    [ "$age_hours" -ge "$max_age_hours" ] || return 1
    say "run $run_id started ${age_hours}h ago (limit ${max_age_hours}h)"
}

# Ends a run whose macOS jobs GitHub never provisioned, then restarts them by
# rerunning the failed jobs of the same run: the commit, the check contexts
# and the green Linux jobs are untouched.
rescue_finished_run() {
    local jobs retryable=0 blocked="" superseded="" job_id job_name _ notes
    jobs=$(gh_api "$api/actions/runs/$run_id/jobs?per_page=100" --paginate \
        --jq '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | [.id, .name, .conclusion] | @tsv')
    if [ -z "$jobs" ]; then
        leave "run $run_id has no failed jobs"
        return 1
    fi

    while IFS=$'\t' read -r job_id job_name _; do
        [ -n "$job_id" ] || continue
        notes=$(gh_api "$api/check-runs/$job_id/annotations" --jq '[.[].message] | join("\n")' || true)
        if grep -q 'not acquired by Runner of type hosted' <<<"$notes"; then
            retryable=$((retryable + 1))
        elif grep -Eq 'higher priority waiting request|was canceled by' <<<"$notes"; then
            # Our own concurrency group or a person superseded this job;
            # rerunning it would compete with the run that replaced it.
            superseded="$superseded $job_name;"
        else
            blocked="$blocked $job_name;"
        fi
    done <<<"$jobs"

    if [ -n "$superseded" ]; then
        leave "run $run_id was superseded:$superseded"
        return 1
    fi
    if [ -n "$blocked" ]; then
        leave "run $run_id has jobs that failed on their own:$blocked"
        return 1
    fi
    if attempt_limit_reached || too_old || ! target_unchanged; then
        say "leaving run $run_id alone"
        return 1
    fi

    if [ "$dry_run" = "1" ]; then
        say "would rerun $retryable job(s) of run $run_id whose runners were never provisioned"
        return 0
    fi

    gh_api -X POST "$api/actions/runs/$run_id/rerun-failed-jobs" >/dev/null
    say "reran $retryable job(s) of run $run_id: their runners were never provisioned"
}

# Ends a run still open with its macOS jobs queued and never started, then
# requeues exactly those jobs.
rescue_queued_run() {
    local jobs running="" other="" young="" stuck="" gating_stuck="" waited=0 oldest=$queue_minutes
    local requeued_attempt
    local job_id job_name job_status job_created job_labels age threshold state

    read_run "$run_id"
    case "$run_status" in
        queued | in_progress) ;;
        *)
            leave "run $run_id is $run_status, not waiting for a runner"
            return 1
            ;;
    esac

    # The wait doubles with each attempt, so a requeued job that lands behind
    # a long queue is given twice as long before it is touched again.
    threshold=$((queue_minutes * run_attempt))

    jobs=$(gh_api "$api/actions/runs/$run_id/jobs?per_page=100" --paginate \
        --jq '.jobs[] | [.id, .name, .status, (.conclusion // ""), .created_at, (.labels | join(","))] | map(tostring) | join("\u001f")')

    while IFS=$'\x1f' read -r job_id job_name job_status job_conclusion job_created job_labels; do
        [ -n "$job_id" ] || continue
        case "$job_status" in
            completed | skipped)
                case "$job_conclusion" in
                    success | skipped | "") ;;
                    *) other="$other $job_name;$job_conclusion;" ;;
                esac
                ;;
            in_progress | running)
                running="$running $job_name;"
                ;;
            queued | pending)
                case ",$job_labels," in
                    *,macos*)
                        age=$((($(now) - $(epoch "$job_created")) / 60))
                        if [ "$age" -ge "$threshold" ]; then
                            [ "$age" -le "$oldest" ] || oldest="$age"
                            stuck="$stuck $job_name(${age}m);"
                            if gating "$job_name"; then
                                gating_stuck="$gating_stuck $job_name(${age}m);"
                            fi
                        else
                            young="$young $job_name(${age}m);"
                        fi
                        ;;
                    *) other="$other $job_name;not-macos;" ;;
                esac
                ;;
            *) other="$other $job_name;not-queued;" ;;
        esac
    done <<<"$jobs"

    # Never stop a job that is genuinely running, and never act on a run whose
    # other jobs are waiting for a reason of their own.
    if [ -n "$running" ]; then
        leave "run $run_id has a job that is already running:$running"
        return 1
    fi
    if [ -n "$other" ]; then
        leave "run $run_id has jobs waiting for another reason:$other"
        return 1
    fi
    if attempt_limit_reached || too_old; then
        say "leaving run $run_id alone"
        return 1
    fi
    if [ -n "$young" ]; then
        leave "run $run_id is inside its ${threshold}m queue allowance:$young"
        return 1
    fi
    if [ -z "$gating_stuck" ]; then
        leave "run $run_id has no gating macOS job queued for ${threshold}m or more:$stuck"
        return 1
    fi

    if ! target_unchanged || ! not_superseded; then
        say "leaving run $run_id alone"
        return 1
    fi

    if [ "$dry_run" = "1" ]; then
        say "would cancel and requeue run $run_id: macOS jobs queued since the run started:$stuck"
        return 0
    fi

    say "cancelling run $run_id: macOS jobs queued for ${oldest}m without a runner:$stuck"
    if ! gh_api -X POST "$api/actions/runs/$run_id/cancel" >/dev/null 2>&1; then
        say "GitHub refused to cancel run $run_id; leaving it alone"
        return 1
    fi
    while :; do
        state=$(gh_api "$api/actions/runs/$run_id" --jq '.status')
        [ "$state" = "completed" ] && break
        if [ "$waited" -ge "$cancel_wait_seconds" ]; then
            say "run $run_id was still $state after ${cancel_wait_seconds}s; leaving it to finish"
            return 1
        fi
        sleep "$poll_seconds"
        waited=$((waited + poll_seconds))
    done
    if ! gh_api -X POST "$api/actions/runs/$run_id/rerun-failed-jobs" >/dev/null; then
        say "could not requeue the cancelled jobs of run $run_id"
        return 1
    fi
    # A rerun is a new attempt; if the count did not move, GitHub accepted the
    # request and requeued nothing, which is worth saying out loud.
    requeued_attempt=$(gh_api "$api/actions/runs/$run_id" --jq '.run_attempt')
    if [ "${requeued_attempt:-$run_attempt}" -le "$run_attempt" ]; then
        say "GitHub accepted the rerun of run $run_id but its attempt count stayed at $run_attempt"
        return 1
    fi
    say "requeued the macOS jobs of run $run_id after a ${oldest}m queue wait (attempt $requeued_attempt):$stuck"
}

sweep() {
    local ids id acted=0
    ids=$(
        {
            gh_api "$api/actions/runs?status=queued&per_page=100" --jq '.workflow_runs[] | select(.name == "CI") | .id'
            gh_api "$api/actions/runs?status=in_progress&per_page=100" --jq '.workflow_runs[] | select(.name == "CI") | .id'
        } | sort -un | head -n "$max_runs"
    )
    if [ -z "$ids" ]; then
        say "no CI run is waiting on a runner"
        return 0
    fi
    for id in $ids; do
        run_id=$id
        if rescue_queued_run; then
            acted=$((acted + 1))
        fi
    done
    say "considered $(printf '%s\n' "$ids" | wc -l | tr -d ' ') waiting run(s), acted on $acted"
}

if [ "$mode" = "sweep" ]; then
    sweep
    exit 0
fi

if [ "$mode" = "stuck" ]; then
    rescue_queued_run || true
    exit 0
fi

read_run "$run_id"
case "$run_conclusion" in
    failure | cancelled) ;;
    *) leave "run $run_id is $run_conclusion, not a failure"; exit 0 ;;
esac
[ "$run_status" = "completed" ] || { leave "run $run_id is still $run_status"; exit 0; }

rescue_finished_run || true
