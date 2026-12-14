#!/bin/sh
# Writes the draft release notes for a release to stdout: where to read
# about it and how to install it.
#
#   packaging/release-notes.sh VERSION
set -eu
v=${1:?usage: release-notes.sh VERSION}
v=${v#v}
repo=${GRAFT_REPO:-404khai/graft}
cat <<MD
See README.md for measured results and docs/STATUS.md for what this release covers.

### Install

\`\`\`sh
curl -fsSL https://raw.githubusercontent.com/$repo/main/scripts/install.sh | sh -s -- $v
\`\`\`

The script installs \`graft\` and \`graftd\` into \`~/.local/bin\` (or \`\$GRAFT_INSTALL_DIR\`) after checking the archive's SHA-256. To install by hand, note that each archive holds a \`graft-$v-<target>/\` directory:

\`\`\`sh
t=x86_64-unknown-linux-gnu   # or aarch64-unknown-linux-gnu, aarch64-apple-darwin
curl -fsSLO "https://github.com/$repo/releases/download/v$v/graft-$v-\$t.tar.gz"
mkdir -p ~/.local/bin
tar -xzf "graft-$v-\$t.tar.gz" -C ~/.local/bin --strip-components=1 "graft-$v-\$t/graft" "graft-$v-\$t/graftd"
\`\`\`

With the GitHub CLI, match the target triple at the end of the asset name (\`'*linux*x86_64*'\` matches nothing):

\`\`\`sh
gh release download v$v --repo $repo --pattern '*x86_64-unknown-linux-gnu.tar.gz*'   # Linux x86_64
gh release download v$v --repo $repo --pattern '*aarch64-unknown-linux-gnu.tar.gz*'  # Linux aarch64
gh release download v$v --repo $repo --pattern '*aarch64-apple-darwin.tar.gz*'       # macOS arm64
\`\`\`

Homebrew: \`brew install ${repo%%/*}/graft/graft\`.

Archives are signed with GitHub artifact attestations; verify one with: \`gh attestation verify ARCHIVE --repo $repo\`
MD
