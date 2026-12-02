#!/usr/bin/env bash
# Usage: bundle.sh [version]
# Builds target/release/Wisp.app: the release binary, its Info.plist and icon,
# signed via sign.sh. The version defaults to Cargo.toml's.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)}"
APP="$ROOT/target/release/Wisp.app"

echo "▸ Building release binary…"
cargo build --release

echo "▸ Assembling Wisp.app…"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/wisp "$APP/Contents/MacOS/wisp"
cp assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

# LSUIElement keeps it out of the Dock from launch. macOS 14 is the floor because the popover
# uses NSApplication.activate().
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Wisp</string>
  <key>CFBundleDisplayName</key><string>Wisp</string>
  <key>CFBundleIdentifier</key><string>dev.wisp.Wisp</string>
  <key>CFBundleExecutable</key><string>wisp</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

"$ROOT/scripts/sign.sh" "$APP"

echo "✓ Built $APP"
