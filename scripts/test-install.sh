#!/bin/sh
# Tests scripts/install.sh against archives laid out like the release
# workflow's, served from a file:// URL, so it runs offline.
#
#   scripts/test-install.sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$(uname -s)/$(uname -m)" in
  Linux/x86_64 | Linux/amd64) target=x86_64-unknown-linux-gnu ;;
  Linux/aarch64 | Linux/arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin/arm64 | Darwin/aarch64) target=aarch64-apple-darwin ;;
  *) echo "skip: no release target for this machine"; exit 0 ;;
esac

sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

# Builds release v$1 into $work/dist; $2 lists the binaries to include.
release() {
  version=$1
  name="graft-$version-$target"
  stage="$work/stage/$name"
  rm -rf "$work/stage" && mkdir -p "$stage" "$work/dist/v$version"
  for bin in $2; do
    printf '#!/bin/sh\necho "%s %s"\n' "$bin" "$version" > "$stage/$bin"
    chmod +x "$stage/$bin"
  done
  echo readme > "$stage/README.md"
  tar -C "$work/stage" -czf "$work/dist/v$version/$name.tar.gz" "$name"
  (cd "$work/dist/v$version" && sha256 "$name.tar.gz" > "$name.tar.gz.sha256")
}

run() {
  GRAFT_DOWNLOAD_BASE="file://$work/dist" GRAFT_INSTALL_DIR="$work/bin" \
    sh "$here/install.sh" "$@" 2> "$work/log"
}

fail() { echo "FAIL: $*"; cat "$work/log"; exit 1; }

release 1.2.3 "graft graftd"
run 1.2.3 || fail "install of a good archive"
[ "$("$work/bin/graft")" = "graft 1.2.3" ] || fail "graft not installed"
[ "$("$work/bin/graftd")" = "graftd 1.2.3" ] || fail "graftd not installed"
[ ! -e "$work/bin/README.md" ] || fail "README.md installed as a binary"
echo "ok: installs graft and graftd from a release archive"

release 1.2.4 "graft graftd"
run v1.2.4 || fail "upgrade with a v-prefixed version"
[ "$("$work/bin/graft")" = "graft 1.2.4" ] || fail "graft not upgraded"
echo "ok: replaces an existing install, accepts a v prefix"

release 1.2.5 "graft graftd"
echo "0000000000000000000000000000000000000000000000000000000000000000  x" \
  > "$work/dist/v1.2.5/graft-1.2.5-$target.tar.gz.sha256"
if run 1.2.5; then fail "a checksum mismatch was accepted"; fi
grep -q "checksum mismatch" "$work/log" || fail "no checksum message"
[ "$("$work/bin/graft")" = "graft 1.2.4" ] || fail "a bad archive replaced graft"
echo "ok: refuses an archive whose checksum does not match"

release 1.2.6 "graft"
if run 1.2.6; then fail "an archive without graftd was accepted"; fi
[ "$("$work/bin/graft")" = "graft 1.2.4" ] || fail "an incomplete archive replaced graft"
echo "ok: refuses an archive missing graftd"

if run 9.9.9; then fail "a missing release was accepted"; fi
echo "ok: fails on a missing release"
