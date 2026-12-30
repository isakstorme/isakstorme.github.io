#!/usr/bin/env bash
# Builds play/stormefish.wasm from the Stormefish commit pinned in Cargo.toml.
set -euo pipefail
cd "$(dirname "$0")"
rustup target list --installed 2>/dev/null | grep -q '^wasm32-wasip1$' || rustup target add wasm32-wasip1
# The search recurses deeply; give it a 16 MB stack instead of the 1 MB default. SIMD makes
# the neural network three times as fast; browsers have it since 2021 (Safari since 2023).
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-zstack-size=16777216 -C target-feature=+simd128" \
    cargo build --release --quiet --target wasm32-wasip1
cp target/wasm32-wasip1/release/stormefish_web.wasm ../play/stormefish.wasm
echo "Built play/stormefish.wasm ($(du -h ../play/stormefish.wasm | cut -f1))"
