#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 4 || ! $2 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo 'Usage: build.sh deb|rpm-fedora|rpm-opensuse VERSION BIN_DIR OUTPUT_DIR' >&2
    exit 2
fi
format=$1
version=$2
bin_dir=$(cd "$3" && pwd)
mkdir -p "$4"
out=$(cd "$4" && pwd)
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

stage() {
    local app=$1 root=$2 icon=$3
    install -Dm755 "$bin_dir/$app" "$root/usr/bin/$app"
    install -Dm644 "$here/$app.desktop" "$root/usr/share/applications/$app.desktop"
    install -Dm644 "$icon" "$root/usr/share/icons/hicolor/256x256/apps/$app.png"
    desktop-file-validate "$root/usr/share/applications/$app.desktop"
}

build_deb() {
    local app=$1 root=$2 summary=$3 extra_depends=$4 recommends=$5
    local arch depends
    arch=$(dpkg --print-architecture)
    mkdir -p "$root/DEBIAN" "$work/shlibs/debian"
    # dpkg-shlibdeps reads Debian package metadata before inspecting ELF dependencies.
    printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$app" "$app" >"$work/shlibs/debian/control"
    depends=$(cd "$work/shlibs" && dpkg-shlibdeps -O -e"$root/usr/bin/$app")
    depends=${depends#shlibs:Depends=}
    {
        printf 'Package: %s\nVersion: %s-1\nSection: devel\nPriority: optional\n' "$app" "$version"
        printf 'Architecture: %s\nMaintainer: Acrux AI <100712023+Chlebqowy@users.noreply.github.com>\n' "$arch"
        printf 'Homepage: https://github.com/Chlebqowy/acrux\n'
        printf 'Depends: %s\n' "$depends${extra_depends:+, $extra_depends}"
        if [[ -n $recommends ]]; then printf 'Recommends: %s\n' "$recommends"; fi
        printf 'Description: %s\n' "$summary"
    } >"$root/DEBIAN/control"
    local package="$out/${app}_${version}-1_${arch}.deb"
    dpkg-deb --root-owner-group --build "$root" "$package"
    dpkg-deb --info "$package"
}

case "$format" in
    deb)
        stage acrux-ai "$work/acrux" "$repo/assets/icon/acrux-ai.png"
        stage meissa "$work/meissa" "$repo/meissa/assets/meissa.png"
        install -Dm644 "$repo/meissa/LICENSE" "$work/meissa/usr/share/doc/meissa/copyright"
        build_deb acrux-ai "$work/acrux" 'Desktop workspace for coding agents' \
            'libxkbcommon0, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2, libgl1, libegl1, libvulkan1' \
            'libgl1-mesa-dri, mesa-vulkan-drivers, xdg-desktop-portal'
        build_deb meissa "$work/meissa" 'Terminal workspace for coding agents' '' 'x-terminal-emulator'
        ;;
    rpm|rpm-fedora|rpm-opensuse)
        stage acrux-ai "$work/payload" "$repo/assets/icon/acrux-ai.png"
        stage meissa "$work/payload" "$repo/meissa/assets/meissa.png"
        install -Dm644 "$repo/meissa/LICENSE" "$work/payload/usr/share/doc/meissa/LICENSE"
        mkdir -p "$work/rpm/SOURCES"
        tar -czf "$work/rpm/SOURCES/acrux-ai-$version-$(uname -m).tar.gz" -C "$work/payload" usr
        suffix=${format#rpm}
        rpm_args=()
        if [[ -n $suffix ]]; then rpm_args=(--define "package_suffix ${suffix/-/.}"); fi
        rpmbuild -bb --define "_topdir $work/rpm" --define "_rpmdir $out" \
            --define "app_version $version" "${rpm_args[@]}" "$here/acrux-ai.spec"
        for package in "$out/$(uname -m)"/*.rpm; do
            rpm -qpl "$package"
            mv "$package" "$out/"
        done
        rmdir "$out/$(uname -m)"
        ;;
    *)
        echo "Unknown Linux package format: $format" >&2
        exit 2
        ;;
esac
