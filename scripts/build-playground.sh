#!/usr/bin/env bash
# Build the web playground: framework -> wasm32, copied next to the
# static page in playground/ as ow.wasm. The .wasm is a build
# artifact (gitignored); CI builds it for the Pages preview.
set -euo pipefail
cd "$(dirname "$0")/.."
if command -v rustup >/dev/null 2>&1; then
  if ! rustup target list --installed | grep -qx wasm32-unknown-unknown; then
    rustup target add wasm32-unknown-unknown
  fi
fi
"${CARGO:-cargo}" build --manifest-path playground/wasm/Cargo.toml \
  --target wasm32-unknown-unknown --release
cp playground/wasm/target/wasm32-unknown-unknown/release/openwork_playground.wasm \
  playground/ow.wasm
echo "playground/ow.wasm built; serve playground/ with any static server"
