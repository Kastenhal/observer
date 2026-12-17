#!/usr/bin/env bash
# Builds Observer for the browser into dist/.
# Needs: Rust (rustup.rs), the wasm32 target and wasm-bindgen-cli (same version as in Cargo.toml):
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version 0.2.130
set -euo pipefail
cd "$(dirname "$0")"
cargo test -p observer-core --quiet
cargo build -p observer-web --target wasm32-unknown-unknown --release
rm -rf dist && mkdir -p dist
wasm-bindgen --target web --no-typescript --out-dir dist target/wasm32-unknown-unknown/release/observer_web.wasm
cp web/index.html web/style.css dist/
ls -la dist
