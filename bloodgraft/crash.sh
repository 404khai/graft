#!/usr/bin/env bash
# Crash-consistency test: kill the Blood daemon (graftd) with SIGKILL while
# store writes are in flight, then check the Root's SQLite store reopens
# cleanly (WAL recovered, integrity_check / foreign_key_check clean, schema
# v14), `graft fsck` succeeds, every graft whose `new` had completed is still
# listed, and graftd restarts and answers a ping.
#
#   bloodgraft/crash.sh [--blood PATH] [--daemon PATH] [--keep]
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
BLOOD="$HERE/build/bloodgraft"
DAEMON="$HERE/build/graftd"
KEEP=0
while [ $# -gt 0 ]; do
  case "$1" in
    --blood) BLOOD=$2; shift 2;;
    --daemon) DAEMON=$2; shift 2;;
    --keep) KEEP=1; shift;;
    *) echo "unknown argument: $1" >&2; exit 2;;
  esac
done
[ -x "$BLOOD" ] || { echo "crash: missing $BLOOD"; exit 2; }
[ -x "$DAEMON" ] || { echo "crash: missing $DAEMON"; exit 2; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/bg-crash-XXXXXX")
REPO="$WORK/repo"
HOME_DIR="$WORK/home"
mkdir -p "$REPO/src" "$HOME_DIR"
export GRAFT_HOME="$HOME_DIR" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export PWD="$REPO"
cd "$REPO"
git init -q -b main
git config user.email a@b.c; git config user.name t
printf 'hello\n' > README.md
printf 'pub fn a() -> u8 { 1 }\n' > src/lib.rs
git add -A; git commit -qm init
export PWD="$REPO"

"$BLOOD" init >/dev/null || { echo "crash: init failed"; exit 1; }
"$BLOOD" new seed >/dev/null 2>&1 || { echo "crash: new failed"; exit 1; }
ROOT_DIR=$(ls -d "$HOME_DIR"/roots/*/ | head -1)
DB="$ROOT_DIR/graft.db"

"$DAEMON" --home "$HOME_DIR" >"$WORK/daemon.out" 2>"$WORK/daemon.err" &
DPID=$!
# Wait for the socket.
for _ in $(seq 1 100); do
  [ -S "$HOME_DIR/run/graftd.sock" ] && break
  sleep 0.05
done
if [ ! -S "$HOME_DIR/run/graftd.sock" ]; then
  echo "crash: daemon did not create $HOME_DIR/run/graftd.sock"
  cat "$WORK/daemon.err"
  kill -9 "$DPID" 2>/dev/null; exit 1
fi

# Writers create grafts and claims while the daemon is up; kill -9 the daemon
# in the middle of this traffic. Every `new` that exits 0 is recorded so the
# test can demand its survival.
DONE="$WORK/done.txt"
STOP="$WORK/stop"
( i=0
  while [ ! -f "$STOP" ] && [ $i -lt 2000 ]; do
    if "$BLOOD" new "w$i" >/dev/null 2>&1; then
      echo "w$i" >> "$DONE"
      "$BLOOD" claim "w$i" src/lib.rs >/dev/null 2>&1 || true
    fi
    i=$((i + 1))
  done
) &
WPID=$!
sleep 0.35
kill -9 "$DPID" 2>/dev/null
wait "$DPID" 2>/dev/null
sleep 0.05
touch "$STOP"
wait "$WPID" 2>/dev/null

PASS=0; FAIL=0
ok() { PASS=$((PASS+1)); echo "  ok   $*"; }
bad() { FAIL=$((FAIL+1)); echo "  FAIL $*"; }

python3 - "$DB" <<'PY'
import sqlite3, sys
db = sqlite3.connect(sys.argv[1])
ic = db.execute("PRAGMA integrity_check").fetchone()[0]
fk = db.execute("PRAGMA foreign_key_check").fetchall()
ver = db.execute("PRAGMA user_version").fetchone()[0]
print(f"integrity={ic} fk_rows={len(fk)} schema={ver}")
sys.exit(0 if ic == "ok" and not fk and ver == 14 else 1)
PY
if [ $? -eq 0 ]; then ok "SQLite integrity_check=ok, foreign_key_check clean, schema v14 after SIGKILL"; else bad "SQLite store did not reopen cleanly"; fi

if "$BLOOD" fsck >"$WORK/fsck.out" 2>"$WORK/fsck.err"; then
  ok "graft fsck exits 0 after crash"
else
  bad "graft fsck failed after crash: $(cat "$WORK/fsck.err" | tail -1)"
fi

# Every graft whose `new` completed before the kill must still be listed.
python3 - "$BLOOD" "$REPO" "$HOME_DIR" "$DONE" <<'PY'
import json, os, subprocess, sys
binp, repo, home, done = sys.argv[1:5]
names = []
if os.path.exists(done):
    names = [x.strip() for x in open(done) if x.strip()]
env = dict(os.environ, GRAFT_HOME=home, PWD=repo)
p = subprocess.run([binp, "ls", "--json"], cwd=repo, env=env, capture_output=True, text=True)
if p.returncode != 0:
    print("ls failed:", p.stderr[:200]); sys.exit(1)
obj = json.loads(p.stdout)
have = {g.get("name") for g in obj.get("grafts", [])}
missing = [n for n in names if n not in have]
print(f"completed={len(names)} listed={len(have)} missing={missing[:5]}")
sys.exit(0 if not missing else 1)
PY
if [ $? -eq 0 ]; then ok "all completed grafts survived the crash"; else bad "completed grafts missing after crash"; fi

# Restart the daemon on the recovered store and ping it.
"$DAEMON" --home "$HOME_DIR" >"$WORK/daemon2.out" 2>"$WORK/daemon2.err" &
DPID2=$!
for _ in $(seq 1 100); do
  [ -S "$HOME_DIR/run/graftd.sock" ] && break
  sleep 0.05
done
if "$BLOOD" daemon status >"$WORK/status.out" 2>"$WORK/status.err"; then
  ok "graftd restarts on the recovered store and answers"
else
  bad "graftd did not answer after restart: $(cat "$WORK/status.err" | tail -1)"
fi
"$BLOOD" daemon stop >/dev/null 2>&1 || true
kill -9 "$DPID2" 2>/dev/null; wait "$DPID2" 2>/dev/null

echo "== crash consistency: $PASS passed, $FAIL failed =="
if [ "$KEEP" = "0" ]; then
  chmod -R u+w "$WORK" 2>/dev/null
  rm -rf "$WORK"
else
  echo "work kept at $WORK"
fi
[ "$FAIL" -eq 0 ]
