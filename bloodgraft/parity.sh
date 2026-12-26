#!/usr/bin/env bash
# Behavioural parity harness: graft 0.5.0 (Rust) against bloodgraft (Blood).
#
#   bloodgraft/parity.sh [--keep] [--rust PATH] [--blood PATH] [--only VERB]
#
# For every CLI verb of graft 0.5.0 the harness runs the same command on an
# identical fixture at the same path with both binaries and compares:
#   - exit status
#   - stdout shape: JSON key sets / sorted dotted key paths
#   - the files each command leaves behind (repo tree and $GRAFT_HOME)
# plus a handful of exact checks (RootId, diff bytes, materialize tree/subject).
# It prints a per-verb table and a coverage summary.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
exec python3 "$ROOT/bloodgraft/parity_harness.py" "$@"
