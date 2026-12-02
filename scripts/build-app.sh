#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="CaptureView"
BIN_NAME="captureview"
DIST="dist"
APP_DIR="$DIST/$APP_NAME.app"

cargo build --release

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "target/release/$BIN_NAME" "$APP_DIR/Contents/MacOS/$BIN_NAME"
cp "Info.plist" "$APP_DIR/Contents/Info.plist"
printf 'APPL????' > "$APP_DIR/Contents/PkgInfo"
chmod +x "$APP_DIR/Contents/MacOS/$BIN_NAME"

echo "Built $APP_DIR"
