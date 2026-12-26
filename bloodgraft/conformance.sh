#!/usr/bin/env bash
# Backend conformance suite: fixture-driven checks ported from
# crates/graft-fs/tests/conformance. Run against reflink, fuse or nfs (or an
# already-mounted directory with --path). See conformance_suite.py --help.
set -u
ROOT=$(cd "$(dirname "$0")" && pwd)
exec python3 "$ROOT/conformance_suite.py" "$@"
