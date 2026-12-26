#!/usr/bin/env bash
# Checks that a disk image holds an application that runs on its own: sealed,
# with every library and notice inside, and able to start.
set -euo pipefail

DMG="${1:?usage: verify-macos-bundle.sh <file.dmg>}"
WORK="$(mktemp -d)"
cleanup() {
  hdiutil detach -quiet "$WORK/volume" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir "$WORK/volume" "$WORK/home"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$WORK/volume" "$DMG"
ditto "$WORK/volume/Vela.app" "$WORK/Vela.app"
APP="$WORK/Vela.app/Contents"

codesign --verify --deep --strict "$WORK/Vela.app"
for notice in LICENSE licenses/rust-crates.txt licenses/npm-packages.txt licenses/libmpv/NOTICE.md; do
  [[ -s "$APP/Resources/$notice" ]] || { echo "Missing notice: $notice" >&2; exit 1; }
done

RPATHS="$(otool -l "$APP/MacOS/vela" | awk '/cmd LC_RPATH/ { getline; getline; print $2 }')"
if [[ "$RPATHS" != "@executable_path/../Frameworks" ]]; then
  echo "Unexpected library search paths: $RPATHS" >&2
  exit 1
fi

# A missing or rejected library ends the process at once. The temporary home
# keeps the data of an installed Vela out of this.
HOME="$WORK/home" "$APP/MacOS/vela" >"$WORK/vela.log" 2>&1 &
PID=$!
sleep 6
if ! kill "$PID" 2>/dev/null; then
  echo "Vela did not stay open:" >&2
  cat "$WORK/vela.log" >&2
  exit 1
fi
wait "$PID" 2>/dev/null || true
echo "$(basename "$DMG") is complete and starts ($(lipo -archs "$APP/MacOS/vela"))"
