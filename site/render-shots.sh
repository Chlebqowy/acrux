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
BIN=${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/screenshot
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
# Capture a real dark-themed Firefox window at the exact App mode host rect (798x780 at +321+99)
# so site/shots/app.webp shows a genuine embedded desktop app instead of the headless placeholder.
render_embedded_app() {
  local base="$1"
  local url="${ACRUX_DEMO_APP_URL:-}"
  local work http_pid="" xvfb_pid="" ff_pid=""
  work="$(mktemp -d)"
  cleanup_embed() {
    kill ${ff_pid:-} ${xvfb_pid:-} ${http_pid:-} 2>/dev/null || true
    rm -rf "$work"
  }
  trap cleanup_embed RETURN

  if [ -z "$url" ]; then
    local serve_dir="$ROOT/site"
    if [ -d "${TMPDIR:-/tmp}/chlebqowy.github.io/naron" ]; then
      serve_dir="${TMPDIR:-/tmp}/chlebqowy.github.io/naron"
    elif [ -d "$ROOT/../agy-pocket/site" ]; then
      serve_dir="$ROOT/../agy-pocket/site"
    fi
    python3 -m http.server 5173 --bind 127.0.0.1 -d "$serve_dir" >/dev/null 2>&1 &
    http_pid=$!
    url="http://localhost:5173/"
  fi

  Xvfb :99 -screen 0 798x780x24 -nolisten tcp >/dev/null 2>&1 &
  xvfb_pid=$!
  sleep 0.8

  mkdir -p "$work/profile"
  cat > "$work/profile/user.js" <<'EOF'
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.tabs.inTitlebar", 0);
user_pref("browser.toolbars.bookmarks.visibility", "never");
user_pref("ui.systemUsesDarkTheme", 1);
user_pref("layout.css.prefers-color-scheme.content-override", 0);
user_pref("extensions.activeThemeID", "firefox-compact-dark@mozilla.org");
user_pref("browser.urlbar.suggest.quicksuggest.nonsponsored", false);
user_pref("browser.urlbar.suggest.quicksuggest.sponsored", false);
user_pref("browser.rights.3.shown", true);
user_pref("browser.discovery.enabled", false);
EOF

  DISPLAY=:99 GTK_THEME=Adwaita:dark firefox --no-remote --profile "$work/profile" \
    --width 798 --height 780 "$url" >/dev/null 2>&1 &
  ff_pid=$!
  sleep 9
  DISPLAY=:99 import -window root "$work/embed.png"

  # Round the embedded window slightly to sit cleanly inside Acrux's work surface frame.
  magick "$work/embed.png" \
    \( +clone -alpha extract -draw "fill black polygon 0,0 0,6 6,0 fill white circle 6,6 6,0" \
       \( +clone -flip \) -compose Multiply -composite \
       \( +clone -flop \) -compose Multiply -composite \) \
    -alpha off -compose CopyOpacity -composite "$work/embed-rounded.png"
  magick "$base" "$work/embed-rounded.png" -geometry +321+99 -composite "$base"
}

for shot in "${SHOTS[@]}"; do
  IFS='|' read -r name demo tabs <<< "$shot"
  echo "== $name"
  if [ "$name" = "app" ]; then
    ACRUX_DEMO=$demo ACRUX_DEMO_TABS=$tabs ACRUX_DEMO_ACTIVE=0 ACRUX_DEMO_LINKED=0 ACRUX_SKY_WORLD=claude \
      ACRUX_SKY_CLOCK=12.5 ACRUX_DEMO_APP=firefox "$BIN" --out "$TMP/$name.png" --size 1440x900 --no-palette
    if command -v Xvfb >/dev/null && command -v firefox >/dev/null && command -v import >/dev/null; then
      render_embedded_app "$TMP/$name.png"
    fi
  else
    ACRUX_DEMO=$demo ACRUX_DEMO_TABS=$tabs ACRUX_DEMO_ACTIVE=0 ACRUX_DEMO_LINKED=0 ACRUX_SKY_WORLD=claude \
      ACRUX_SKY_CLOCK=12.5 "$BIN" --out "$TMP/$name.png" --size 1440x900 --no-palette
  fi
  magick "$TMP/$name.png" -quality 84 -define webp:method=6 "$OUT/$name.webp"
done

# The page background: the app's sky with the base dimmed (stars as in the app) so the screenshots
# stand out; tall enough for the whole page.
cargo run -q --example site_sky -- --out "$TMP/sky.png" --size 1600x4800 --dim 0.55
magick "$TMP/sky.png" -quality 78 -define webp:method=6 "$ROOT/site/sky.webp"
ls -la "$OUT" "$ROOT/site/sky.webp"
