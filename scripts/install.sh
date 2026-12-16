#!/bin/sh
# Installs graft and graftd from a GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/404khai/graft/main/scripts/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- 0.3.0          # a specific version
#
# GRAFT_VERSION     version to install (default: the latest release)
# GRAFT_INSTALL_DIR where to put the binaries (default: ~/.local/bin)
#
# The archive's .sha256 file is checked before anything is installed.
# Supported: Linux x86_64 and aarch64 (glibc 2.35+), macOS arm64.
set -eu

repo=${GRAFT_REPO:-404khai/graft}
base=${GRAFT_DOWNLOAD_BASE:-https://github.com/$repo/releases/download}
dir=${GRAFT_INSTALL_DIR:-$HOME/.local/bin}
version=${1:-${GRAFT_VERSION:-}}

say() { printf 'graft-install: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v tar >/dev/null 2>&1 || die "tar is required"

os=$(uname -s)
arch=$(uname -m)
case "$os/$arch" in
  Linux/x86_64 | Linux/amd64) target=x86_64-unknown-linux-gnu ;;
  Linux/aarch64 | Linux/arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin/arm64 | Darwin/aarch64) target=aarch64-apple-darwin ;;
  *) die "no prebuilt archive for $os $arch; build from source: cargo install --locked --git https://github.com/$repo graft-cli graft-daemon" ;;
esac

if [ -z "$version" ]; then
  latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest") ||
    die "could not find the latest release; pass a version"
  version=${latest##*/}
fi
version=${version#v}
case "$version" in
  '' | */* | *' '*) die "could not tell the version from '$version'; pass one, e.g. 0.3.0" ;;
esac

name="graft-$version-$target"
url="$base/v$version/$name.tar.gz"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 130' INT TERM

say "downloading $url"
curl -fsSL -o "$tmp/$name.tar.gz" "$url" || die "download failed: $url"
curl -fsSL -o "$tmp/$name.tar.gz.sha256" "$url.sha256" || die "download failed: $url.sha256"

expected=$(cut -d' ' -f1 < "$tmp/$name.tar.gz.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/$name.tar.gz" | cut -d' ' -f1)
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$tmp/$name.tar.gz" | cut -d' ' -f1)
else
  die "sha256sum or shasum is required to check the download"
fi
[ -n "$expected" ] && [ "$expected" = "$actual" ] ||
  die "checksum mismatch for $name.tar.gz (expected $expected, got $actual)"

tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
for bin in graft graftd; do
  [ -f "$tmp/$name/$bin" ] || die "$name.tar.gz has no $bin"
done

mkdir -p "$dir"
for bin in graft graftd; do
  cp "$tmp/$name/$bin" "$dir/$bin.tmp.$$"
  chmod 755 "$dir/$bin.tmp.$$"
  mv -f "$dir/$bin.tmp.$$" "$dir/$bin"
done

say "installed $("$dir/graft" --version) and graftd to $dir"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) say "$dir is not on your PATH; add it, e.g.: export PATH=\"$dir:\$PATH\"" ;;
esac
