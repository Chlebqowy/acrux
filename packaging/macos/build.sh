#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 || ! $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]]; then
    echo 'Usage: build.sh VERSION BIN_DIR OUTPUT_DIR' >&2
    exit 2
fi
version=$1
bin_dir=$(cd "$2" && pwd)
mkdir -p "$3"
out=$(cd "$3" && pwd)
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
payload="$work/payload"
apps="$payload/Applications"

make_app() {
    local name=$1 id=$2 executable=$3 icon=$4
    local contents="$apps/$name.app/Contents" iconset="$work/$id.iconset" size
    mkdir -p "$contents/MacOS" "$contents/Resources" "$iconset"
    install -m755 "$executable" "$contents/MacOS/$id"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" "$icon" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        sips -z "$((size * 2))" "$((size * 2))" "$icon" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$contents/Resources/AppIcon.icns"
    cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$name</string>
    <key>CFBundleIdentifier</key><string>io.github.chlebqowy.$id</string>
    <key>CFBundleExecutable</key><string>$id</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version%%-*}</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    plutil -lint "$contents/Info.plist"
}

make_app 'Acrux AI' acrux-ai "$bin_dir/acrux-ai" "$repo/assets/icon/acrux-ai.png"
resources="$apps/Acrux AI.app/Contents/Resources"
install -m644 "$repo/LICENSE" "$repo/THIRD_PARTY_NOTICES.txt" "$resources/"
for app in "$apps/"*.app; do
    codesign --force --sign - "$app"
    codesign --verify --deep --strict "$app"
done

mkdir -p "$payload/usr/local/bin"
ln -s '/Applications/Acrux AI.app/Contents/MacOS/acrux-ai' "$payload/usr/local/bin/acrux-ai"

components="$work/components.plist"
pkgbuild --analyze --root "$payload" "$components"
# Upgrades always replace the copy under /Applications, also an older version number (4.x betas
# to 1.0.0).
/usr/libexec/PlistBuddy -c 'Set :0:BundleIsRelocatable false' "$components"
/usr/libexec/PlistBuddy -c 'Set :0:BundleIsVersionChecked false' "$components"
mkdir -p "$work/scripts"
install -m755 "$repo/packaging/restart-running.sh" "$work/scripts/restart-running.sh"
printf '#!/bin/sh\n"$(dirname "$0")/restart-running.sh" /usr/local/bin/acrux-ai\n' >"$work/scripts/postinstall"
chmod 755 "$work/scripts/postinstall"
package="$out/acrux-ai-$version-macos-$arch.pkg"
pkgbuild --root "$payload" --component-plist "$components" --install-location / \
    --scripts "$work/scripts" \
    --identifier io.github.chlebqowy.acrux-ai --version "${version%%-*}" "$package"
pkgutil --payload-files "$package"
