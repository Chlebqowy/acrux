#!/usr/bin/env bash
# Publishes site/ to https://chlebqowy.github.io/acrux/ (the acrux/ folder of the public
# Chlebqowy/chlebqowy.github.io repo; its root page and other project folders are not touched).
#
#   bash site/publish.sh [commit message]
set -euo pipefail

MSG="${1:-Update the Acrux AI page}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHECKOUT="${TMPDIR:-/tmp}/chlebqowy.github.io"

if [[ -d "$CHECKOUT/.git" ]]; then
  git -C "$CHECKOUT" pull --ff-only -q
else
  rm -rf "$CHECKOUT"
  gh repo clone Chlebqowy/chlebqowy.github.io "$CHECKOUT" -- -q
fi

mkdir -p "$CHECKOUT/acrux"
rsync -a --delete \
  --exclude='.shots/' \
  --exclude='.gitignore' \
  --exclude='render-shots.sh' \
  --exclude='publish.sh' \
  "$ROOT/site/" "$CHECKOUT/acrux/"

git -C "$CHECKOUT" add -A acrux
if git -C "$CHECKOUT" diff --cached --quiet; then
  echo "Nothing to publish."
  exit 0
fi

git -C "$CHECKOUT" commit -q -m "$MSG"
git -C "$CHECKOUT" push -q
echo "Published: https://chlebqowy.github.io/acrux/"
