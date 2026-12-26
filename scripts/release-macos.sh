#!/usr/bin/env bash
# Builds the macOS disk image that releases offer.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
bash scripts/generate-notices.sh

# Tauri calls macOS tools by name, and others may shadow them: pyenv, for example,
# installs an incompatible xattr. A directory with only that one leaves the rest
# of the PATH alone.
TOOLS="$(mktemp -d)"
trap 'rm -rf "$TOOLS"' EXIT
ln -s /usr/bin/xattr "$TOOLS/xattr"
PATH="$TOOLS:$PATH" npm run tauri build -- --bundles dmg --config tauri.release.conf.json
