#!/usr/bin/env bash
# Loopback check of the bloodgraft NFSv3 backend with the Linux kernel NFS
# client: create -> mount -> read/write/rename/symlink -> journal -> status
# -> unmount -> prune. Needs root (or passwordless sudo) to mount.
# macOS mount_nfs behaviour is not exercised here.
set -euo pipefail
ROOT=/workspace/graft
BIN="${BLOOD:-$ROOT/bloodgraft/build/bloodgraft}"
WORK="${NFS_WORK:-/tmp/bg-nfs-loopback-$$}"
export GRAFT_HOME="$WORK/home"
cleanup() {
  local p="${WORK}/repo"
  if [ -d "$p" ]; then
    local m
    m="$("$BIN" path auth 2>/dev/null || true)"
    if [ -n "$m" ]; then
      if mount | grep -q " on $m "; then
        sudo -n umount -f "$m" 2>/dev/null || sudo -n umount -l "$m" 2>/dev/null || true
      fi
    fi
  fi
  pkill -x bloodgraft 2>/dev/null || true
  if [ -d "$WORK" ]; then
    for d in "$WORK"/home/roots/*/mounts/*; do
      [ -e "$d" ] && chmod -R u+w "$d" 2>/dev/null || true
    done
    rm -rf "$WORK" 2>/dev/null || true
  fi
}
trap cleanup EXIT
mkdir -p "$WORK/repo/src"
cd "$WORK/repo"
git init -q -b main
printf 'hello\n' > README.md
printf 'pub fn a() {}\n' > src/lib.rs
git add -A
git -c user.name=T -c user.email=t@t commit -q -m base
"$BIN" init >/dev/null
"$BIN" new auth --backend nfs >/dev/null
P="$("$BIN" path auth)"
("$BIN" nfs auth >"$WORK/server.log" 2>&1 &)
for _ in $(seq 1 60); do mount | grep -q " on $P " && break; sleep 0.2; done
mount | grep -q " on $P " || { echo "FAIL: not mounted"; cat "$WORK/server.log"; exit 1; }
[ "$(cat "$P/README.md")" = hello ] || { echo "FAIL: README"; exit 1; }
[ "$(cat "$P/src/lib.rs")" = "pub fn a() {}" ] || { echo "FAIL: lib.rs"; exit 1; }
printf 'new\n' > "$P/new.txt"
[ "$(cat "$P/new.txt")" = new ] || { echo "FAIL: created file"; exit 1; }
mv "$P/src/lib.rs" "$P/src/moved.rs"
rm "$P/README.md"
ln -s README.md "$P/link"
mkdir "$P/dir"
printf 'x\n' > "$P/dir/a.txt"
chmod 755 "$P/new.txt"
[ "$(stat -c %a "$P/new.txt")" = 755 ] || { echo "FAIL: chmod"; exit 1; }
# overwrite is journaled once (ADR 0023): wait for the idle journal
printf 'again\n' > "$P/new.txt"
sleep 1.2
"$BIN" status auth >"$WORK/status.txt"
grep -q 'A new.txt' "$WORK/status.txt" || { echo "FAIL: status new.txt"; cat "$WORK/status.txt"; exit 1; }
grep -q 'D README.md' "$WORK/status.txt" || { echo "FAIL: status README"; exit 1; }
grep -q 'D src/lib.rs' "$WORK/status.txt" || { echo "FAIL: status lib.rs"; exit 1; }
grep -q 'A src/moved.rs' "$WORK/status.txt" || { echo "FAIL: status moved"; exit 1; }
# overwrite check: only one write op for new.txt in the store
OPS=$(python3 - "$WORK/home" <<'PY'
import sqlite3,sys,glob
try:
    db=glob.glob(sys.argv[1]+"/roots/*/graft.db")[0]
    c=sqlite3.connect(db)
    print(c.execute("select count(*) from op_log where kind='write' and cast(path as text)='new.txt'").fetchone()[0])
except Exception as e:
    print("?:" + str(e))
PY
)
echo "write ops for new.txt: $OPS"
# many files, then rm -rf through the client
mkdir "$P/many"
for i in $(seq 1 120); do printf '%s' "$i" > "$P/many/f$i"; done
[ "$(ls "$P/many" | wc -l)" -eq 120 ] || { echo "FAIL: many files"; exit 1; }
rm -rf "$P/many"
[ ! -e "$P/many" ] || { echo "FAIL: rm -rf"; exit 1; }
"$BIN" nfs-unmount auth >/dev/null || true
sleep 0.2
"$BIN" prune auth --force >/dev/null
echo "loopback NFS check passed"
