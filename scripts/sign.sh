#!/usr/bin/env bash
# Usage: sign.sh <path/to/Wisp.app>
# Signs with the stable local identity (see setup-signing.sh) and the hardened
# runtime. Falls back to ad-hoc when the identity isn't there (CI, a fresh Mac).
set -euo pipefail

APP="$1"
IDENTITY="${SIGN_IDENTITY:-Wisp Local Signing}"

if ! security find-identity -p codesigning | grep -qF "\"$IDENTITY\""; then
    echo "⚠ No \"$IDENTITY\" identity; signing ad-hoc."
    echo "  Fix once with: ./scripts/setup-signing.sh"
    IDENTITY="-"
fi

echo "▸ Signing with ${IDENTITY/#-/ad-hoc}…"
codesign --force --sign "$IDENTITY" --options runtime "$APP"
codesign --verify --strict "$APP"
