#!/usr/bin/env bash
# Renders the screenshots of the website and the README (site/shots/*.webp, screenshots/release.png)
# from the demo mode of Acrux Testing, in a throwaway profile, so no real settings are read or changed.
#
#   bash site/render-shots.sh              # everything, 4 at a time (JOBS=n)
#   bash site/render-shots.sh chat themes  # only these; "sky" is the page background
#
# Every shot uses the Orbit palette (--no-palette) and no phone-link tint, so the colours match each
# other and the page. SHOT_BIN=<path> skips the build. Needs ImageMagick (`magick`).
set -eu
cd "$(dirname "$0")/.."
export ROOT=$PWD
export OUT=$ROOT/site/shots
export TMP=$ROOT/site/.shots
export SIZE=1760x1100
mkdir -p "$OUT" "$TMP"
if [ -z "${SHOT_BIN:-}" ]; then
  cargo build --features testing --example screenshot --example site_sky
  SHOT_BIN=${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/screenshot
  [ -f "$SHOT_BIN.exe" ] && SHOT_BIN=$SHOT_BIN.exe
fi
export SHOT_BIN

# name|demo scenario|tabs|environment|extra arguments
SHOTS=(
  "app|populated|app,claude,editor,terminal|ACRUX_SKY_WORLD=claude ACRUX_DEMO_APP=firefox|"
  "chat|streaming|claude,codex,agy,editor|ACRUX_SKY_WORLD=claude|"
  "home|empty|agy,claude,codex||"
  "approve|permission|claude,claude|ACRUX_SKY_WORLD=claude|"
  "question|question|codex,claude||"
  "editor|populated|editor,claude,terminal,files|ACRUX_SKY_WORLD=claude|"
  "terminal|populated|terminal,claude,editor,files|ACRUX_SKY_WORLD=claude|"
  "files|populated|files,claude,editor,terminal|ACRUX_SKY_WORLD=claude|"
  "usage|populated|usage,claude,editor,terminal|ACRUX_SKY_WORLD=claude|"
  "manual|populated|editor,claude,terminal|ACRUX_SKY_WORLD=claude|--keys alt+m --frames 30"
  "pet|populated|claude,codex|ACRUX_SKY_WORLD=claude|--click-at 700,1035 --type /pet --keys enter"
  "git|populated|git-pr,claude,editor|ACRUX_SKY_WORLD=claude|"
)
# The themes picture: one slanted strip of the same window per stock theme.
THEMES=(orbit black-hole slate starlight aurora-light paper)

# Capture a real dark-themed Firefox window at the exact App mode host rect (1118x980 at +321+99)
# so site/shots/app.webp shows a genuine embedded desktop app instead of the headless placeholder.
# A subshell, so its cleanup runs once, when it ends.
render_embedded_app() (
  local base="$1"
  local url="${ACRUX_DEMO_APP_URL:-}"
  local work http_pid="" xvfb_pid="" ff_pid=""
  work="$(mktemp -d)"
  cleanup_embed() {
    kill ${ff_pid:-} ${xvfb_pid:-} ${http_pid:-} 2>/dev/null || true
    rm -rf "$work"
  }
  trap cleanup_embed EXIT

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

  Xvfb :99 -screen 0 1118x980x24 -nolisten tcp >/dev/null 2>&1 &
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

  # On a Wayland desktop Firefox would open there instead of in Xvfb.
  env -u WAYLAND_DISPLAY MOZ_ENABLE_WAYLAND=0 GDK_BACKEND=x11 DISPLAY=:99 GTK_THEME=Adwaita:dark firefox --no-remote --profile "$work/profile" \
    --width 1118 --height 980 "$url" >/dev/null 2>&1 &
  ff_pid=$!
  # Wait until the page is drawn (many colours), then let it settle.
  local colours=0 try
  for try in $(seq 25); do
    sleep 1
    DISPLAY=:99 import -window root -resize 25% "$work/probe.png" 2>/dev/null || continue
    colours=$(magick "$work/probe.png" -format %k info:)
    if [ "$colours" -gt 2000 ]; then break; fi
  done
  if [ "$colours" -le 2000 ]; then echo "app: Firefox drew nothing, kept the placeholder"; return 0; fi
  sleep 2
  DISPLAY=:99 import -window root "$work/embed.png"

  # Round the embedded window slightly to sit cleanly inside Acrux's work surface frame.
  magick "$work/embed.png" \
    \( +clone -alpha extract -draw "fill black polygon 0,0 0,6 6,0 fill white circle 6,6 6,0" \
       \( +clone -flip \) -compose Multiply -composite \
       \( +clone -flop \) -compose Multiply -composite \) \
    -alpha off -compose CopyOpacity -composite "$work/embed-rounded.png"
  magick "$base" "$work/embed-rounded.png" -geometry +321+99 -composite "$base"
)

render() {
  IFS='|' read -r name demo tabs vars extra <<< "$1"
  local profile
  profile=$(mktemp -d)
  mkdir -p "$profile"/{config,state,data,cache}
  # shellcheck disable=SC2086  # vars and extra are lists
  env XDG_CONFIG_HOME="$profile/config" XDG_STATE_HOME="$profile/state" XDG_DATA_HOME="$profile/data" \
    XDG_CACHE_HOME="$profile/cache" ACRUX_NO_UPDATE_CHECK=1 ACRUX_DEMO="$demo" ACRUX_DEMO_TABS="$tabs" \
    ACRUX_DEMO_ACTIVE=0 ACRUX_DEMO_LINKED=0 ACRUX_SKY_CLOCK=12.5 $vars \
    "$SHOT_BIN" --out "$TMP/$name.png" --size "$SIZE" --no-palette $extra > "$TMP/$name.log" 2>&1 \
    || { echo "FAILED: $name (see $TMP/$name.log)"; rm -rf "$profile"; return 1; }
  rm -rf "$profile"
  if [ "$name" = app ] && command -v Xvfb >/dev/null && command -v firefox >/dev/null && command -v import >/dev/null; then
    render_embedded_app "$TMP/$name.png"
  fi
  # The star spirit's profile, close up.
  if [ "$name" = pet ]; then magick "$TMP/pet.png" -crop 460x600+650+250 +repage "$TMP/pet.png"; fi
  case $name in theme-*) ;; *) magick "$TMP/$name.png" -quality 86 -define webp:method=6 "$OUT/$name.webp" ;; esac
  echo "rendered $name"
}
export -f render render_embedded_app

themes_picture() {
  local w=${SIZE%x*} h=${SIZE#*x} n=${#THEMES[@]} slant=140 i x0 x1
  local args=(-size "$SIZE" xc:none)
  for i in "${!THEMES[@]}"; do
    x0=$(( i * (w + slant) / n )) x1=$(( (i + 1) * (w + slant) / n ))
    args+=("(" "$TMP/theme-${THEMES[i]}.png" "(" -size "$SIZE" xc:black -fill white
      -draw "polygon $x0,0 $x1,0 $((x1 - slant)),$h $((x0 - slant)),$h" ")"
      -alpha off -compose CopyOpacity -composite ")" -compose Over -composite)
  done
  magick "${args[@]}" -background black -alpha remove -quality 86 -define webp:method=6 "$OUT/themes.webp"
}

wanted() { [ ${#ONLY[@]} -eq 0 ] || [[ " ${ONLY[*]} " == *" $1 "* ]]; }
ONLY=("$@")
QUEUE=()
for shot in "${SHOTS[@]}"; do wanted "${shot%%|*}" && QUEUE+=("$shot"); done
if wanted themes; then
  for theme in "${THEMES[@]}"; do QUEUE+=("theme-$theme|populated|claude,codex,agy|ACRUX_THEME=$theme|"); done
fi
if [ ${#QUEUE[@]} -gt 0 ]; then
  printf '%s\0' "${QUEUE[@]}" | xargs -0 -P "${JOBS:-4}" -I{} bash -c 'set -eu; render "$1"' _ {}
fi
if wanted themes; then themes_picture; fi
if wanted chat; then mkdir -p screenshots; cp "$TMP/chat.png" screenshots/release.png; fi

# The page background: the app's sky with the base dimmed (stars as in the app) so the screenshots
# stand out; tall enough for the whole page.
if wanted sky; then
  "$(dirname "$SHOT_BIN")/site_sky" --out "$TMP/sky.png" --size 1600x4800 --dim 0.55
  magick "$TMP/sky.png" -quality 78 -define webp:method=6 "$ROOT/site/sky.webp"
fi
ls -la "$OUT" "$ROOT/site/sky.webp"
