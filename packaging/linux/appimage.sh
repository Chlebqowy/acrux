#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 || ! $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo 'Usage: appimage.sh VERSION BIN_DIR OUTPUT_DIR' >&2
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

case "$arch" in
    x86_64)
        tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
        ;;
    aarch64)
        tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
        ;;
    *)
        echo "Unsupported AppImage architecture: $arch" >&2
        exit 1
        ;;
esac

download() {
    curl --fail --location --silent --show-error --retry 3 "$1" --output "$2"
    printf '%s  %s\n' "$3" "$2" | sha256sum --check
}

download "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" \
    "$work/appimagetool" "$tool_sha"
download "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" \
    "$work/runtime" "$runtime_sha"
chmod +x "$work/appimagetool"

make_image() {
    local app=$1 icon=$2 appdir="$work/$1.AppDir" image="$out/$1-$version-$arch.AppImage"
    install -Dm755 "$bin_dir/$app" "$appdir/usr/bin/$app"
    install -Dm644 "$icon" "$appdir/$app.png"
    ln -s "$app.png" "$appdir/.DirIcon"
    sed "s@^Exec=/usr/bin/@Exec=@" "$here/$app.desktop" >"$appdir/$app.desktop"
    desktop-file-validate "$appdir/$app.desktop"
    if [[ $app == meissa ]]; then
        install -m755 "$here/meissa-apprun" "$appdir/AppRun"
        install -Dm644 "$repo/meissa/LICENSE" "$appdir/usr/share/doc/meissa/LICENSE"
    else
        ln -s "usr/bin/$app" "$appdir/AppRun"
    fi
    ARCH="$arch" VERSION="$version" "$work/appimagetool" --appimage-extract-and-run \
        --runtime-file "$work/runtime" "$appdir" "$image"
    "$image" --appimage-extract-and-run --help
}

make_image acrux-ai "$repo/assets/icon/acrux-ai.png"
make_image meissa "$repo/meissa/assets/meissa.png"
