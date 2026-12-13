#!/usr/bin/env bash
# Builds the source tarball and vendored crate archive for openSUSE Build Service (OBS)
# and pushes them to an OBS project (default: home:Chlebqowy7/acrux-ai).
#
#   bash packaging/obs/update.sh [OBS_PROJECT] [GIT_REF]
set -euo pipefail

PROJECT="${1:-home:Chlebqowy7}"
REF="${2:-HEAD}"
PKG="acrux-ai"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

VERSION="$(git -C "$ROOT" show "$REF:Cargo.toml" | sed -n 's/^version = "\([^"]*\)"/\1/p' | head -n1)"
PKG_VERSION="${VERSION/-/\~}"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

echo "== Exporting $PKG $PKG_VERSION from $REF"
SRC_DIR="$WORK/$PKG-$PKG_VERSION"
mkdir -p "$SRC_DIR"
git -C "$ROOT" archive "$REF" | tar -x -C "$SRC_DIR"
tar -czf "$WORK/$PKG-$PKG_VERSION.tar.gz" -C "$WORK" "$PKG-$PKG_VERSION"

echo "== Vendoring crates (offline OBS build)"
(cd "$SRC_DIR" && nice -n 19 ionice -c 3 cargo vendor --locked vendor >/dev/null)
tar -C "$SRC_DIR" -cf - vendor | nice -n 19 ionice -c 3 zstd -T2 -12 -q -o "$WORK/vendor.tar.zst"

echo "== Syncing OBS package $PROJECT/$PKG"
if ! osc ls "$PROJECT" | grep -qx "$PKG"; then
  osc meta pkg "$PROJECT" "$PKG" -F - <<EOF
<package name="$PKG" project="$PROJECT">
  <title>Acrux AI</title>
  <description>Desktop workspace for coding agents (Antigravity, Claude Code, Codex, Kimi and local LLMs).</description>
  <url>https://github.com/Chlebqowy/acrux</url>
</package>
EOF
fi

OSC_DIR="$WORK/osc"
mkdir -p "$OSC_DIR"
(cd "$OSC_DIR" && osc co "$PROJECT" "$PKG" >/dev/null)
PKG_DIR="$OSC_DIR/$PROJECT/$PKG"

# Remove stale source tarballs before copying the new one.
find "$PKG_DIR" -maxdepth 1 -name "$PKG-*.tar.gz" -delete
cp "$WORK/$PKG-$PKG_VERSION.tar.gz" "$PKG_DIR/"
cp "$WORK/vendor.tar.zst" "$PKG_DIR/"
sed "s/^Version:.*/Version:        $PKG_VERSION/" "$ROOT/packaging/obs/$PKG.spec" > "$PKG_DIR/$PKG.spec"
cp "$ROOT/packaging/obs/_constraints" "$PKG_DIR/_constraints"

(
  cd "$PKG_DIR"
  osc addremove
  osc ci -m "Update $PKG to $VERSION"
)
echo "== Uploaded $PROJECT/$PKG ($PKG_VERSION)"
