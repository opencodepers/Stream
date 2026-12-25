#!/usr/bin/env bash
# Build the browser version of Stream into one static folder.
# Usage: tools/build-web.sh [out-dir]   (default: dist-web)
set -euo pipefail
cd "$(dirname "$0")/.."

out="${1:-dist-web}"
if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "wasm-bindgen 0.2.130 is required in PATH" >&2
  exit 1
fi

export CARGO_PROFILE_DEV_DEBUG=0
cargo build --locked --release --target wasm32-unknown-unknown --bin stream

rm -rf "$out"
mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out" --out-name stream \
  target/wasm32-unknown-unknown/release/stream.wasm
# Binaryen shrinks the wasm-bindgen output further. It is optional so a local
# build without binaryen still works; the Pages workflow installs it.
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-sign-ext \
    --enable-nontrapping-float-to-int --enable-mutable-globals \
    --enable-reference-types --enable-multivalue \
    -o "$out/stream_bg.wasm" "$out/stream_bg.wasm"
else
  echo "wasm-opt not found; skipping the Binaryen size pass" >&2
fi
cp index.html "$out/index.html"
echo "Browser build ready in $out"
