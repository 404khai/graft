#!/usr/bin/env bash
# Checks the ADR registry against the tree:
#
#   1. every file in docs/decisions/ is named NNNN-<slug>.md, no number is
#      used twice, and no number between 0001 and the last one is missing;
#   2. every citation in the tree resolves to a file in docs/decisions/,
#      including each endpoint of a range and each entry of a comma list.
#      bench/results/ is skipped: those CSVs measure a past run.
#
# Two pull requests that both take the next free number, or a renumber that
# leaves a citation behind, fail here rather than in review.
#
#   scripts/check-adrs.sh [root]
set -euo pipefail

root=${1:-$(cd "$(dirname "$0")/.." && pwd)}
root=$(cd "$root" && pwd)
decisions=$root/docs/decisions
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ ! -d "$decisions" ]; then
    printf 'adr registry: %s has no docs/decisions\n' "$root" >&2
    exit 1
fi

fail=0
bad() {
    printf 'adr registry: %s\n' "$1" >&2
    fail=1
}

# One line per ADR file: "<number> <file name>".
for file in "$decisions"/*.md; do
    [ -e "$file" ] || continue
    name=${file##*/}
    case ${name%%-*} in
    [0-9][0-9][0-9][0-9]) ;;
    *)
        bad "$name is not named NNNN-<slug>.md"
        continue
        ;;
    esac
    printf '%s %s\n' "${name%%-*}" "$name" >>"$work/registry"
done

cut -d' ' -f1 "$work/registry" | sort >"$work/numbers"

while IFS= read -r number; do
    [ -n "$number" ] || continue
    files=$(awk -v n="$number" '$1 == n { files = files (files == "" ? "" : " ") $2 } END { print files }' "$work/registry")
    bad "$number is used by more than one file: $files"
done < <(uniq -d "$work/numbers")

last=$(tail -n 1 "$work/numbers" || true)
if [ -n "$last" ]; then
    index=1
    while [ "$index" -le "$((10#$last))" ]; do
        number=$(printf '%04d' "$index")
        grep -qx "$number" "$work/numbers" || bad "$number has no file"
        index=$((index + 1))
    done
fi

find "$root" \
    \( -name .git -o -name target -o -name node_modules -o -path "$root/bench/results" \) -prune -o \
    -type f -print0 |
    xargs -0 -r grep -HoIE 'ADRs?[[:space:]~][0-9]{3,4}([^0-9A-Za-z[:space:]][[:space:]]*[0-9]{3,4})*' \
        >"$work/citations" || true

citations=0
while IFS= read -r hit; do
    file=${hit%:*ADR*}
    match=${hit#"$file":}
    while IFS= read -r number; do
        [ -n "$number" ] || continue
        while [ ${#number} -lt 4 ]; do number=0$number; done
        citations=$((citations + 1))
        grep -qx "$number" "$work/numbers" ||
            bad "${file#"$root"/} cites ADR $number, which has no file"
    done < <(printf '%s\n' "$match" | tr -cs '0-9' '\n')
done <"$work/citations"

if [ "$fail" -ne 0 ]; then
    exit 1
fi

printf 'adr registry: %s adrs, no duplicate or missing number; %s citations resolve\n' \
    "$(wc -l <"$work/numbers" | tr -d ' ')" "$citations"
