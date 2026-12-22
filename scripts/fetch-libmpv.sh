#!/usr/bin/env bash
# Downloads the pinned prebuilt libmpv that Vela links against and bundles, so
# neither developers nor end users need a system mpv. macOS only for now.
#
# Build: media-kit/libmpv-darwin-build (https://github.com/media-kit/libmpv-darwin-build).
# License: LGPL-3.0-or-later (mpv built with -Dgpl=false, FFmpeg without
# --enable-gpl or --enable-nonfree).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Shared with native/build.rs, which refuses to build against another version.
VERSION="$(tr -d '[:space:]' < "$ROOT/native/libmpv.version")"
DEST="$ROOT/native/vendor/libmpv"
STAMP="$DEST/.version"

if [[ "$VERSION" != "v0.7.3" ]]; then
  echo "Update the pinned checksums below for libmpv $VERSION" >&2
  exit 1
fi

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Fetching libmpv is only implemented for macOS; install your distribution's libmpv development package instead." >&2
  exit 1
fi

# Per-architecture builds: half the size of the universal one, and their load
# commands can be edited without splitting fat binaries.
case "$(uname -m)" in
  arm64)
    FLAVOR="macos-arm64-video-full"
    SHA256="9bb168ec908b4801f4231f411e3278a0aea644a2b03ce375c880d2813ab7f949"
    ;;
  x86_64)
    FLAVOR="macos-amd64-video-full"
    SHA256="a80df4079e8a15db2237993bd4787fdd87ecb1e3c36de5dd832f4e4385f77704"
    ;;
  *)
    echo "Unsupported architecture: $(uname -m)" >&2
    exit 1
    ;;
esac

NAME="libmpv-libs_${VERSION}_${FLAVOR}"
URL="https://github.com/media-kit/libmpv-darwin-build/releases/download/${VERSION}/${NAME}.tar.gz"

if [[ -f "$STAMP" && "$(cat "$STAMP")" == "$NAME" ]]; then
  echo "libmpv $VERSION ($FLAVOR) is already in $DEST"
  exit 0
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

echo "Downloading libmpv $VERSION ($FLAVOR)"
curl --proto '=https' --tlsv1.2 --fail --location --silent --show-error --output "$WORK/libmpv.tar.gz" "$URL"
if ! echo "$SHA256  $WORK/libmpv.tar.gz" | shasum -a 256 --check --status; then
  echo "Checksum mismatch for $URL" >&2
  exit 1
fi
tar -xzf "$WORK/libmpv.tar.gz" -C "$WORK"

# The libraries keep rpaths into the build machine's Nix store, which are dead
# anywhere else. Editing load commands invalidates their signatures, so they are
# re-signed ad hoc; release bundles are signed again when packaged.
for library in "$WORK/$NAME"/*.dylib; do
  otool -l "$library" \
    | awk '/cmd LC_RPATH/ { getline; getline; if ($2 ~ /^\/nix\/store\//) print $2 }' \
    | while read -r rpath; do
        install_name_tool -delete_rpath "$rpath" "$library"
      done
  codesign --force --sign - "$library"
done

rm -rf "$DEST"
mkdir -p "$DEST"
cp "$WORK/$NAME"/*.dylib "$DEST/"
echo "$NAME" > "$STAMP"
echo "libmpv $VERSION installed in $DEST"
