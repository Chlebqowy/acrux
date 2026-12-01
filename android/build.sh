#!/usr/bin/env bash
# Builds the preview APKs on an Android device, in Termux:
#   pkg install rust aapt aapt2 apksigner openjdk-21
# The first run downloads Google's Android 33 platform (65 MB) for its android.jar; Termux's own
# is too new for its aapt2. ANDROID_JAR=<path> uses another one.
#   android/build.sh [--open]      --open: show Android's installer for each APK
# Output: ~/storage/downloads (else target/apk): acrux-landscape.apk and acrux-portrait.apk.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
work=$root/target/apk

case $(uname -m) in
    aarch64) abi=arm64-v8a ;;
    x86_64) abi=x86_64 ;;
    *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac
for tool in cargo aapt aapt2 curl unzip zipalign apksigner keytool; do
    command -v "$tool" >/dev/null || { echo "missing $tool (see the top of this script)" >&2; exit 1; }
done

cargo build --release --manifest-path "$here/Cargo.toml" --target-dir "$root/target/android"

rm -rf "$work"
mkdir -p "$work/lib/$abi" "$work/res/mipmap-xxxhdpi"
cp "$root/target/android/release/libacrux_android.so" "$work/lib/$abi/"
cp "$root/assets/icon/acrux-ai.png" "$work/res/mipmap-xxxhdpi/icon.png"

# A local debug key, made once; Android only updates an app signed with the same key.
key=$HOME/.config/acrux-ai/preview.keystore
if [ ! -f "$key" ]; then
    mkdir -p "$(dirname "$key")"
    keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias preview \
        -keyalg RSA -keysize 2048 -validity 10000 -dname CN=acrux-preview
fi

jar=${ANDROID_JAR:-}
if [ -z "$jar" ]; then
    jar=$HOME/.cache/acrux-ai/android-33.jar
    if [ ! -f "$jar" ]; then
        mkdir -p "$(dirname "$jar")"
        curl -fL -o "$work/platform.zip" https://dl.google.com/android/repository/platform-33_r02.zip
        echo "f851b13fe89f8510a1250df5e8593e86176b2428f4f3cbe0e304a85818c07bc8  $work/platform.zip" |
            sha256sum -c -
        unzip -p "$work/platform.zip" '*/android.jar' >"$jar.part"
        mv "$jar.part" "$jar"
        rm "$work/platform.zip"
    fi
fi
aapt2 compile --dir "$work/res" -o "$work/res.zip"

out=$work
[ -d "$HOME/storage/downloads" ] && out=$HOME/storage/downloads

package() { # name, application id, label, screenOrientation
    sed -e "s/@ID@/$2/" -e "s/@LABEL@/$3/" -e "s/@ORIENTATION@/$4/" \
        "$here/AndroidManifest.xml" >"$work/AndroidManifest.xml"
    aapt2 link --manifest "$work/AndroidManifest.xml" -I "$jar" -o "$work/$1.unaligned" \
        "$work/res.zip"
    (cd "$work" && aapt add "$1.unaligned" "lib/$abi/libacrux_android.so" >/dev/null)
    zipalign -f 4 "$work/$1.unaligned" "$work/$1.aligned"
    apksigner sign --ks "$key" --ks-pass pass:android --out "$out/$1.apk" "$work/$1.aligned"
    rm -f "$work/$1.unaligned" "$work/$1.aligned" "$out/$1.apk.idsig"
    echo "built $out/$1.apk"
}

package acrux-landscape ai.acrux.preview "Acrux" sensorLandscape
package acrux-portrait ai.acrux.preview.portrait "Acrux portrait" sensorPortrait

if [ "${1:-}" = --open ]; then
    for apk in acrux-landscape acrux-portrait; do
        termux-open "$out/$apk.apk"
        read -r -p "Install $apk, then press Enter. "
    done
fi
