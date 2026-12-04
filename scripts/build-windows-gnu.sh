#!/usr/bin/env bash
# Cross-compile the Windows desktop app and CLI from Linux (GNU target).
# Needs: mingw-w64, rustup target add x86_64-pc-windows-gnu
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --release --workspace
( cd app/src-tauri && cargo build --release --target x86_64-pc-windows-gnu )
cargo build --release --target x86_64-pc-windows-gnu -p rw-cli
OUT=dist/RedWings-Enterprise-win64-portable
rm -rf "$OUT" && mkdir -p "$OUT"
cp app/src-tauri/target/x86_64-pc-windows-gnu/release/red-wings.exe "$OUT/"
cp app/src-tauri/target/x86_64-pc-windows-gnu/release/WebView2Loader.dll "$OUT/"
cp target/x86_64-pc-windows-gnu/release/redwings.exe "$OUT/redwings-cli.exe"
mkdir -p "$OUT/data" && cp data/gamedata.json data/loot.json "$OUT/data/"
cp README.md LICENSE THIRD_PARTY.md "$OUT/"
echo "built $OUT"
