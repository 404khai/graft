# 0043: One-step install from release archives
Status: accepted
## Context
A field report (Planx, wave 1) installed v0.2.1 on Ubuntu 24.04 with
`tar -xf graft-0.2.1-x86_64-unknown-linux-gnu.tar.gz && cp graft graftd
~/.local/bin/`, which fails: each archive holds one
`graft-<version>-<target>/` directory (with `graft`, `graftd`,
`README.md`, `LICENSE`), and the README only said to "put `graft` and
`graftd` on your `PATH`". Homebrew's formula installs from the same
archives with `bin.install "graft", "graftd"`.
## Options considered
1. Flat archives (files at the top level). The quoted command would
   work, but extracting scatters `README.md` and `LICENSE` into the
   current directory and can overwrite a project's own, and anyone who
   already scripted the directory layout breaks. Archives of other Rust
   CLIs (ripgrep, fd, bat) use the same versioned directory, so users and
   tools expect it.
2. An install script: detects the target, resolves the latest release,
   checks the archive's `.sha256` and installs both binaries into
   `~/.local/bin`. One command, nothing to get wrong, but `curl | sh` is
   one more file to maintain and some users will not pipe to a shell.
3. A documented hand-install snippet that extracts just the two
   binaries with `tar --strip-components=1`, in the README and in every
   release's notes.
## Decision
Options 2 and 3; the archive layout is unchanged. `scripts/install.sh`
is the one obvious step, served from `main`; the README and the release
notes (`packaging/release-notes.sh`, used by the release workflow) also
give the hand snippet for those who read before they run. They also give a
`gh release download --pattern` per platform that matches the target
triple at the end of the asset name: a later report found
`--pattern '*linux*x86_64*'` matches nothing, because the triple puts
the architecture before the OS. Asset names stay as they are; the
triple is what Rust, Homebrew and the script already use, and aliases
would double every release's assets and checksums. Keeping the
layout means the Homebrew formula and existing archives need no change.
## Consequences
- CI runs the script offline against fixture archives (good install,
  upgrade, checksum mismatch, missing binary, missing release) and
  online against a published release on Linux and macOS, and runs the
  release notes' snippet with GNU tar and bsdtar.
- The script lives on `main`, so a change to the archive name or layout
  must update the script, its test and the snippet together.
- The README's snippet names a version; bump it with each release, like
  the status line.
