#!/bin/sh
# Compiles the compiler itself to WebAssembly for the project page.
# Usage: tools/build_web.sh <output folder>
set -e
cd "$(dirname "$0")/.."
cargo build --release --lib --target wasm32-unknown-unknown
wasm-opt -O3 target/wasm32-unknown-unknown/release/blocks.wasm -o "$1/compiler.wasm"
