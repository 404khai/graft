#!/usr/bin/env bash
# End-to-end check for the daemon mount lifecycle (bloodgraft-daemon-mount):
# daemon start -> IPC mount (FUSE) -> write inside the mount -> status/diff
# reflect it -> IPC unmount -> remount -> prune -> restart remounts a live
# graft -> shutdown unmounts everything.
set -u
export PATH="$HOME/.blood/bin:$PATH"
ROOT_SRC="$(cd "$(dirname "$0")" && pwd)"
BG="$ROOT_SRC/build"
if [ ! -x "$BG/bloodgraft" ] || [ ! -x "$BG/graftd" ]; then
  (cd "$ROOT_SRC" && blood load . >/dev/null && \
    blood build bloodgraft.main -o build/bloodgraft >/dev/null && \
    blood build bloodgraft.graftd.main -o build/graftd >/dev/null) || {
    echo "cannot build bloodgraft/graftd"; exit 1; }
fi
T=$(mktemp -d /tmp/bgdm-e2e-XXXXXX)
export GRAFT_HOME="$T/home"
REPO="$T/repo"
DPID=""
mkdir -p "$REPO" "$GRAFT_HOME"
cd "$REPO"
git init -q && git config user.email a@b && git config user.name a
echo hello > README.md
mkdir src && echo 'pub fn a() -> u8 { 1 }' > src/lib.rs
git add -A && git commit -qm init
fail() { echo "FAIL: $*"; exit 1; }
cleanup() {
  [ -n "$DPID" ] && kill "$DPID" 2>/dev/null && wait "$DPID" 2>/dev/null
  for m in $(grep -o "$T[^ ]*" /proc/self/mountinfo | sort -u); do fusermount3 -uz "$m" 2>/dev/null; done
  sleep 0.2
  rm -rf "$T"
}
trap cleanup EXIT
start_daemon() {
  "$BG/graftd" --home "$GRAFT_HOME" >"$T/daemon.out" 2>>"$T/daemon.err" &
  DPID=$!
  for i in $(seq 1 100); do [ -S "$GRAFT_HOME/run/graftd.sock" ] && return 0; sleep 0.05; done
  fail "daemon socket did not appear"
}
rpc() {
  python3 - "$GRAFT_HOME/run/graftd.sock" "$@" <<'PY'
import socket,sys,json
sock=sys.argv[1]; method=sys.argv[2]; params=json.loads(sys.argv[3])
s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM); s.connect(sock)
s.sendall((json.dumps({"jsonrpc":"2.0","id":1,"method":method,"params":params})+"\n").encode())
buf=b""
while not buf.endswith(b"\n"):
    d=s.recv(4096)
    if not d: break
    buf+=d
s.close()
print(buf.decode().strip())
PY
}
"$BG/bloodgraft" init >/dev/null || fail "init"
ROOT=$("$BG/bloodgraft" root --json --root "$REPO" | python3 -c 'import sys,json;print(json.load(sys.stdin)["root"])')

start_daemon
"$BG/bloodgraft" fuse new w --root "$REPO" >/dev/null 2>&1 || fail "fuse new"
"$BG/bloodgraft" fuse unmount w --root "$REPO" >/dev/null 2>&1 || fail "fuse unmount"

M=$(rpc mount "{\"root\":\"$ROOT\",\"graft\":\"w\"}")
echo "mount: $M"
MP=$(echo "$M" | python3 -c 'import sys,json;r=json.load(sys.stdin);print(r["result"]["path"])')
[ -d "$MP" ] && grep -q " $MP " /proc/self/mountinfo || fail "not mounted after IPC mount"
rpc mounts '{}' | python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; assert len(r)==1 and r[0]=={"graft":"w","path":"'"$MP"'","root":"'"$ROOT"'"}, r' || fail "mounts mismatch"

echo "changed" >> "$MP/README.md"
echo "new file" > "$MP/new.txt"
ST=$("$BG/bloodgraft" status w --root "$REPO" --json)
echo "$ST" | grep -q '"kind":"M","path":"README.md"' || fail "status missing M README.md: $ST"
echo "$ST" | grep -q '"kind":"A","path":"new.txt"' || fail "status missing A new.txt: $ST"

U=$(rpc unmount "{\"root\":\"$ROOT\",\"graft\":\"w\"}")
echo "unmount: $U"
echo "$U" | python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; assert r=={"lazy":False,"was_mounted":True}, r' || fail "unmount shape"
grep -q " $MP " /proc/self/mountinfo && fail "still mounted after unmount"
rpc unmount "{\"root\":\"$ROOT\",\"graft\":\"w\"}" | python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; assert r=={"lazy":False,"was_mounted":False}, r' || fail "second unmount shape"

rpc mount "{\"root\":\"$ROOT\",\"graft\":\"w\"}" | grep -q "\"path\":\"$MP\"" || fail "remount"
P=$(rpc prune "{\"root\":\"$ROOT\",\"graft\":\"w\"}")
echo "prune: $P"
echo "$P" | python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; assert r=={"lazy":False,"was_mounted":True}, r' || fail "prune shape"
[ ! -e "$MP" ] || fail "mount point left after prune"
rpc mounts '{}' | python3 -c 'import sys,json; r=json.load(sys.stdin)["result"]; assert r==[], r' || fail "mounts not empty after prune"

# A live graft with no daemon is remounted on the next start, and shutdown unmounts it.
kill "$DPID" 2>/dev/null; wait "$DPID" 2>/dev/null; DPID=""
"$BG/bloodgraft" fuse new x --root "$REPO" >/dev/null 2>&1 || fail "fuse new x"
start_daemon
for i in $(seq 1 100); do rpc mounts '{}' | grep -q '"graft":"x"' && break; sleep 0.05; done
MX=$(rpc mounts '{}' | python3 -c 'import sys,json;r=json.load(sys.stdin);print(r["result"][0]["path"])')
grep -q " $MX " /proc/self/mountinfo || fail "live graft not remounted on start"
rpc shutdown '{}' | python3 -c 'import sys,json; r=json.load(sys.stdin); assert r["result"] is None, r' || fail "shutdown"
wait "$DPID" 2>/dev/null; DPID=""
sleep 0.1
for i in $(seq 1 100); do grep -q " $MX " /proc/self/mountinfo || break; sleep 0.05; done
grep -q " $MX " /proc/self/mountinfo && fail "shutdown left a mount"
echo "DAEMON_MOUNT_E2E_OK"
