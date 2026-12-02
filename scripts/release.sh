#!/usr/bin/env bash
# Usage: release.sh [version]
# Builds Wisp.app via bundle.sh, then packages dist/Wisp-<version>.zip and
# dist/Wisp-<version>.dmg (with an Applications shortcut to drag onto).
# The release workflow passes the tag without its leading v.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

VERSION="${1:-$(grep -m1 '^version' "$ROOT/Cargo.toml" | cut -d'"' -f2)}"
APP="$ROOT/target/release/Wisp.app"
DIST="$ROOT/dist"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

"$ROOT/scripts/bundle.sh" "$VERSION"

mkdir -p "$DIST"

echo "▸ Zipping…"
ZIP="$DIST/Wisp-$VERSION.zip"
rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

echo "▸ Building DMG…"
DMG="$DIST/Wisp-$VERSION.dmg"
STAGE="$WORK/dmg/Wisp"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname Wisp -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG" >/dev/null

echo "✓ $ZIP"
echo "✓ $DMG"
