#!/usr/bin/env bash
# Writes THIRD_PARTY_NOTICES.txt (needs cargo-about: cargo install cargo-about --features cli).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
crates=$(mktemp)
trap 'rm -f "$crates"' EXIT
# -o: cargo-about refuses a redirected stdout under PowerShell.
cargo about generate --locked --fail -o "$crates" packaging/licenses/about.hbs
{
    cat "$crates"
    for file in assets/fonts/*_OFL.txt assets/fonts/NERD_FONTS_LICENSE.txt assets/flags/TWEMOJI_LICENSE.txt; do
        printf '\n================================================================================\n%s\n\n' "${file##*/}"
        cat "$file"
    done
} | tr -d '\r' >THIRD_PARTY_NOTICES.txt
