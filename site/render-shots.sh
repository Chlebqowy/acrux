#!/usr/bin/env bash
# Renders the website's screenshots (site/shots/*.webp) from Acrux's demo mode.
#
#   bash site/render-shots.sh
#
# Every shot uses the Orbit palette (--no-palette), no phone-link tint and the Claude sky, so the
# colours match each other and the page. Converted to WebP with ImageMagick (`magick`).
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
OUT=$ROOT/site/shots
TMP=$ROOT/site/.shots
mkdir -p "$OUT" "$TMP"
cargo build --example screenshot
BIN=$ROOT/target/debug/examples/screenshot
[ -f "$BIN.exe" ] && BIN=$BIN.exe

# name demo-scenario tabs
SHOTS=(
  "chat|populated|claude,editor,terminal,files"
  "home|empty|claude,claude"
  "approve|permission|claude,claude"
  "question|question|claude,claude"
  "editor|populated|editor,claude,terminal,files"
  "terminal|populated|terminal,claude,editor,files"
  "files|populated|files,claude,editor,terminal"
  "usage|populated|usage,claude,editor,terminal"
  "app|populated|app,claude,editor,terminal"
)
for shot in "${SHOTS[@]}"; do
  IFS='|' read -r name demo tabs <<< "$shot"
  echo "== $name"
  ACRUX_DEMO=$demo ACRUX_DEMO_TABS=$tabs ACRUX_DEMO_ACTIVE=0 ACRUX_DEMO_LINKED=0 ACRUX_SKY_WORLD=claude \
    ACRUX_SKY_CLOCK=12.5 "$BIN" --out "$TMP/$name.png" --size 1440x900 --no-palette
  magick "$TMP/$name.png" -quality 84 -define webp:method=6 "$OUT/$name.webp"
done

# The page background: the app's sky with the base dimmed (stars as in the app) so the screenshots
# stand out; tall enough for the whole page.
cargo run -q --example site_sky -- --out "$TMP/sky.png" --size 1600x4800 --dim 0.55
magick "$TMP/sky.png" -quality 78 -define webp:method=6 "$ROOT/site/sky.webp"
ls -la "$OUT" "$ROOT/site/sky.webp"
