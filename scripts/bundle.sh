#!/bin/bash
# Usage: bundle.sh [release|debug] [app-dir] [version]
# Builds Stats.app (build/Stats.app by default): the binary, Resources/Info.plist and the icon,
# signed by sign.sh. A version, when given, overrides the one in Info.plist; release.sh passes it.
set -euo pipefail

CONFIG="${1:-release}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Stats"
APP_DIR="${2:-$ROOT/build/$APP_NAME.app}"
VERSION="${3:-}"
# The executable's name, as CFBundleExecutable gives it.
EXECUTABLE="$(/usr/libexec/PlistBuddy -c "Print :CFBundleExecutable" "$ROOT/Resources/Info.plist")"
MIN_MACOS="$(/usr/libexec/PlistBuddy -c "Print :LSMinimumSystemVersion" "$ROOT/Resources/Info.plist")"

echo "▸ Building ($CONFIG)…"
swift build -c "$CONFIG" --package-path "$ROOT"

BIN_PATH="$(swift build -c "$CONFIG" --package-path "$ROOT" --show-bin-path)/$EXECUTABLE"

echo "▸ Assembling $APP_NAME.app…"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS"
mkdir -p "$APP_DIR/Contents/Resources"

# SwiftPM's build engine links without telling ld the SDK, so the binary records the deployment
# target as its SDK version, and AppKit then draws the older control style for compatibility.
# Stamping the real SDK version gives the current system look.
SDK_VERSION="$(xcrun --sdk macosx --show-sdk-version)"
vtool -set-build-version macos "$MIN_MACOS" "$SDK_VERSION" -replace \
    -output "$APP_DIR/Contents/MacOS/$EXECUTABLE" "$BIN_PATH"
cp "$ROOT/Resources/Info.plist" "$APP_DIR/Contents/Info.plist"
cp "$ROOT/Resources/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"

if [[ -n "$VERSION" ]]; then
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP_DIR/Contents/Info.plist"
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP_DIR/Contents/Info.plist"
fi

"$ROOT/scripts/sign.sh" "$APP_DIR"

echo "✓ Built $APP_DIR"
echo "  Run:  open \"$APP_DIR\""
