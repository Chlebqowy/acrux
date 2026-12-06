#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 || ! $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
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
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    plutil -lint "$contents/Info.plist"
}

make_app 'Acrux AI' acrux-ai "$bin_dir/acrux-ai" "$repo/assets/icon/acrux-ai.png"
clang -fobjc-arc -framework Foundation "$here/meissa-launcher.m" -o "$work/meissa-launcher"
make_app Meissa meissa "$work/meissa-launcher" "$repo/meissa/assets/meissa.png"
meissa="$apps/Meissa.app/Contents"
install -m755 "$bin_dir/meissa" "$meissa/MacOS/meissa-cli"
install -m755 "$here/Meissa.command" "$meissa/Resources/Meissa.command"
install -m644 "$repo/meissa/LICENSE" "$meissa/Resources/LICENSE"
codesign --force --sign - "$meissa/MacOS/meissa-cli"

for app in "$apps/"*.app; do
    codesign --force --sign - "$app"
    codesign --verify --deep --strict "$app"
done

mkdir -p "$payload/usr/local/bin"
ln -s '/Applications/Acrux AI.app/Contents/MacOS/acrux-ai' "$payload/usr/local/bin/acrux-ai"
ln -s /Applications/Meissa.app/Contents/MacOS/meissa-cli "$payload/usr/local/bin/meissa"

components="$work/components.plist"
pkgbuild --analyze --root "$payload" "$components"
# Upgrades should always replace the copies under /Applications.
for index in 0 1; do
    /usr/libexec/PlistBuddy -c "Set :$index:BundleIsRelocatable false" "$components"
done
package="$out/acrux-ai-meissa-$version-macos-$arch.pkg"
pkgbuild --root "$payload" --component-plist "$components" --install-location / \
    --identifier io.github.chlebqowy.acrux-meissa --version "$version" "$package"
pkgutil --payload-files "$package"
