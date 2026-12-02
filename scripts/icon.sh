#!/bin/sh
# Regenerates Resources/AppIcon.icns from assets/icon.svg. Only needed after editing the SVG;
# the .icns is committed so bundling doesn't need a rasterizer. Requires rsvg-convert
# (`brew install librsvg`).
set -eu
cd "$(dirname "$0")/.."

iconset=$(mktemp -d)/AppIcon.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  rsvg-convert -w "$size" -h "$size" assets/icon.svg -o "$iconset/icon_${size}x${size}.png"
  rsvg-convert -w $((size * 2)) -h $((size * 2)) assets/icon.svg -o "$iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$iconset" -o Resources/AppIcon.icns
echo "wrote Resources/AppIcon.icns"
