#!/usr/bin/env bash
# Collects the license notices of what is compiled into Vela, for the release
# bundle. Requires cargo-about (https://github.com/EmbarkStudios/cargo-about).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/native/licenses/generated"

rm -rf "$OUT"
mkdir -p "$OUT"
cd "$ROOT/native"
cargo about generate --locked --fail --output-file "$OUT/rust-crates.txt" about.hbs

# The only npm package that ends up in the frontend.
{
  echo "@tauri-apps/api, used under the MIT license."
  echo
  cat "$ROOT/node_modules/@tauri-apps/api/LICENSE_MIT"
} > "$OUT/npm-packages.txt"
echo "License notices written to $OUT"
