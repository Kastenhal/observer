#!/usr/bin/env bash
# Finds Rust code the app never uses. observer-core's items are `pub`, so rustc can't tell on its
# own; this builds a scratch copy with core as a private module of observer-web, where rustc's
# dead-code warnings cover everything. Prints the warnings; nothing printed = nothing unused.
# Tests don't count as use: code only tests call is dead too.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cp -r "$root/Cargo.toml" "$root/Cargo.lock" "$root/crates" "$tmp/"
W="$tmp/crates/observer-web/src"
cp -r "$tmp/crates/observer-core/src" "$W/core" && mv "$W/core/lib.rs" "$W/core/mod.rs"
sed -i 's/observer_core::/crate::core::/g' "$W"/*.rs
sed -i 's/\bcrate::/crate::core::/g' "$W"/core/*.rs
line=$(grep -n "^mod \|^use " "$W/lib.rs" | head -1 | cut -d: -f1)
sed -i "${line}i mod core;" "$W/lib.rs"
grep -q '^serde_json' "$tmp/crates/observer-web/Cargo.toml" || sed -i '/^serde-wasm-bindgen/a serde_json = "1"' "$tmp/crates/observer-web/Cargo.toml"
cd "$tmp"
CARGO_TARGET_DIR="$root/target/deadcode" cargo check -p observer-web --target wasm32-unknown-unknown --release --message-format short 2>&1 \
  | grep -E "^crates/.*(warning|error)" | sed "s#^crates/observer-web/src/core/#observer-core/src/#; s#^crates/#crates/#" || true
