#!/bin/sh
# Builds the WASM module into web/pkg. Needs wasm-bindgen-cli in the same
# version as the wasm-bindgen crate in Cargo.lock.
set -eu
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown -p kff-web
wasm-bindgen --target web --no-typescript --out-dir web/pkg \
    target/wasm32-unknown-unknown/release/kff_web.wasm
