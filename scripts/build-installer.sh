#!/usr/bin/env bash
# Build the Windows installer from Linux: cross-compile, stage, run makensis.
# Needs: mingw-w64, nsis, rustup target x86_64-pc-windows-gnu
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '"version"' app/src-tauri/tauri.conf.json | sed -E 's/.*"([0-9.]+)".*/\1/')
./scripts/build-windows-gnu.sh
STAGE=dist/installer-stage
rm -rf "$STAGE" && mkdir -p "$STAGE/data"
cp app/src-tauri/target/x86_64-pc-windows-gnu/release/red-wings.exe "$STAGE/"
cp app/src-tauri/target/x86_64-pc-windows-gnu/release/WebView2Loader.dll "$STAGE/"
cp target/x86_64-pc-windows-gnu/release/redwings.exe "$STAGE/redwings-cli.exe"
cp app/src-tauri/icons/icon.ico "$STAGE/"
cp README.md THIRD_PARTY.md "$STAGE/"
cp LICENSE "$STAGE/LICENSE.txt"
cp data/gamedata.json data/loot.json "$STAGE/data/"
OUT="dist/FFXIV-RedWings-Enterprise-Setup-$VERSION.exe"
makensis -V2 -DVERSION="$VERSION" -DSRC="$PWD/$STAGE" -DOUT="$PWD/$OUT" app/installer/setup.nsi
sha256sum "$OUT"
