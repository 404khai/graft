#!/usr/bin/env bash
# Tests scripts/check-adrs.sh: a clean registry passes, and a duplicate
# number, a gap, a malformed file name and a citation with no file each fail
# with the offending number and file named.
#
# The fixtures compose their citation text at run time, so this file holds no
# citation of its own for the real check to trip over.
#
#   scripts/test-check-adrs.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
script=$root/scripts/check-adrs.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

adr() { # root number slug
    mkdir -p "$1/docs/decisions"
    : >"$1/docs/decisions/$2-$3.md"
}

cite() { # root file text
    mkdir -p "$1/$(dirname "$2")"
    printf '%s\n' "$3" >>"$1/$2"
}

expect_ok() { # what root
    if out=$(bash "$script" "$2" 2>&1); then
        printf 'ok: %s passes\n' "$1"
    else
        printf 'FAIL: %s should pass but does not:\n%s\n' "$1" "$out" >&2
        exit 1
    fi
}

expect_bad() { # what root want...
    local what=$1 dir=$2 want
    shift 2
    if out=$(bash "$script" "$dir" 2>&1); then
        printf 'FAIL: %s should fail but passes:\n%s\n' "$what" "$out" >&2
        exit 1
    fi
    for want in "$@"; do
        case $out in
        *"$want"*) ;;
        *)
            printf 'FAIL: %s fails without naming "%s":\n%s\n' "$what" "$want" "$out" >&2
            exit 1
            ;;
        esac
    done
    printf 'ok: %s fails and names %s\n' "$what" "$want"
}

clean=$work/clean
adr "$clean" 0001 a
adr "$clean" 0002 b
adr "$clean" 0003 c
cite "$clean" docs/notes.md "$(printf 'AD%s %s is covered.\nAD%ss %s, %s too.' R 0001 R 0002 0003)"
mkdir -p "$clean/bench/results"
cite "$clean" bench/results/run.csv "cell,$(printf 'AD%s %s' R 0099)"
expect_ok "a clean registry, with a citation in bench/results that has no file" "$clean"

duplicate=$work/duplicate
adr "$duplicate" 0001 a
adr "$duplicate" 0002 b
adr "$duplicate" 0002 c
expect_bad "a number used twice" "$duplicate" "0002 is used by more than one file" "0002-b.md" "0002-c.md"

gap=$work/gap
adr "$gap" 0001 a
adr "$gap" 0003 c
expect_bad "a missing number" "$gap" "0002 has no file"

dangling=$work/dangling
adr "$dangling" 0001 a
cite "$dangling" docs/notes.md "$(printf 'AD%s %s' R 0009)"
expect_bad "a citation with no file" "$dangling" \
    "docs/notes.md cites AD$(printf 'R %s' 0009), which has no file"

malformed=$work/malformed
adr "$malformed" 0001 a
: >"$malformed/docs/decisions/76-narrow.md"
expect_bad "a file not named NNNN-<slug>.md" "$malformed" "76-narrow.md is not named"

expect_ok "this repository" "$root"
