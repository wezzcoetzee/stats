#!/usr/bin/env bash
# Usage: sign.sh <path/to/App.app>
# Signs with the stable local identity (see setup-signing.sh) when there is one, so the
# signature stays the same across rebuilds. Falls back to ad-hoc, which is enough to run Stats on
# your own Mac.
set -euo pipefail

APP="$1"
IDENTITY="${SIGN_IDENTITY:-Stats Local Signing}"

if ! security find-identity -p codesigning | grep -qF "\"$IDENTITY\""; then
    echo "▸ No \"$IDENTITY\" identity; signing ad-hoc (./scripts/setup-signing.sh creates one)."
    IDENTITY="-"
fi

echo "▸ Signing with ${IDENTITY/#-/ad-hoc}…"
codesign --force --sign "$IDENTITY" --options runtime "$APP"
codesign --verify --strict "$APP"
