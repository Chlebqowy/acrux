#!/usr/bin/env bash
# Builds and installs Acrux AI from this checkout, for the current user, on Linux and macOS.
# Windows: install.ps1. Phones and tablets: Acrux is desktop only, use Orbit instead.
#
#   ./install.sh [--testing] [--yes] [--skip-deps] [--dry-run] [--uninstall]
#     --testing    Acrux Testing instead: a separate app next to Acrux, with its own settings
#     --yes        don't ask before installing packages or Rust
#     --skip-deps  don't touch system packages (you installed them yourself)
#     --dry-run    only print what would be done
#     --uninstall  remove what this script installed (settings are kept)
set -euo pipefail

ORBIT_URL="https://chlebqowy.github.io/orbit/"
MIN_RUST="1.95"
APP=acrux-ai NAME="Acrux AI" build_args=(--bin acrux-ai)
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

yes=0 skip_deps=0 dry=0 uninstall=0
for arg in "$@"; do
    case $arg in
        --testing) APP=acrux-ai-testing NAME="Acrux AI Testing" build_args=(--features testing --bin acrux-ai-testing) ;;
        --yes|-y) yes=1 ;;
        --skip-deps) skip_deps=1 ;;
        --dry-run) dry=1 ;;
        --uninstall) uninstall=1 ;;
        --help|-h) sed -n '2,11s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) echo "unknown option: $arg (see --help)" >&2; exit 2 ;;
    esac
done

say() { printf '[Acrux] %s\n' "$*"; }
die() { printf '[Acrux] %s\n' "$*" >&2; exit 1; }
run() {
    if ((dry)); then printf '  + %s\n' "$*"; else "$@"; fi
}
confirm() {
    ((yes || dry)) && return 0
    local answer
    read -r -p "[Acrux] $1 [y/N] " answer </dev/tty || return 1
    [[ $answer == [yY]* ]]
}
as_root() {
    if ((dry || EUID == 0)); then run "$@"
    elif command -v sudo >/dev/null; then run sudo "$@"
    elif command -v doas >/dev/null; then run doas "$@"
    else die "need root for: $* (install sudo or doas, or run it yourself and use --skip-deps)"; fi
}

# ---- phones and tablets ------------------------------------------------------------------
mobile_stop() {
    cat >&2 <<EOF

  ================================================================
   Acrux AI is a DESKTOP app. It does not run on $1.

   $2
   $ORBIT_URL
  ================================================================

EOF
    exit 1
}

check_mobile() {
    local os machine
    os=$(uname -o 2>/dev/null || true)
    machine=$(uname -m)
    if [[ -n ${TERMUX_VERSION:-} || ${PREFIX:-} == *com.termux* || $os == Android || -e /system/build.prop ]]; then
        mobile_stop "Android" "Install the Orbit app instead:"
    fi
    if [[ -e /proc/ish || $machine == iPhone* || $machine == iPad* ]]; then
        mobile_stop "iOS / iPadOS" "Orbit, the mobile sibling, is Android only for now (no iOS app):"
    fi
}

# ---- platform ----------------------------------------------------------------------------
unsupported() {
    cat >&2 <<EOF
[Acrux] $1

What you can do:
  1. Install these yourself, then run:  ./install.sh --skip-deps
       a C compiler and linker, pkg-config, git
       Rust $MIN_RUST or newer (https://rustup.rs)
       development files: libxkbcommon (+ x11 part), wayland, libX11, libXcursor,
       libXi, libXrandr, fontconfig
       at run time: a Vulkan driver or OpenGL (Mesa), xdg-desktop-portal (folder dialog)
  2. Or build inside a Distrobox container of a supported distro (arch, debian, fedora,
     opensuse, void), which can open windows on your desktop:
       distrobox create -n acrux -i archlinux && distrobox enter acrux
       ./install.sh
EOF
    exit 1
}

# The package family of this Linux, from /etc/os-release (ID, then ID_LIKE).
linux_family() {
    local ID='' ID_LIKE='' file=${OS_RELEASE:-/etc/os-release}
    # shellcheck disable=SC1090
    [[ -r $file ]] && . "$file"
    case $ID in
        steamos|bazzite|chimeraos|endless|ubuntu-core|vanilla|blendos|opensuse-microos|opensuse-aeon|opensuse-kalpa|opensuse-leap-micro|sle-micro)
            echo immutable; return ;;
        nixos) echo nix; return ;;
    esac
    if [[ -e ${OSTREE_MARKER:-/run/ostree-booted} ]]; then echo immutable; return; fi
    local id
    for id in $ID $ID_LIKE; do
        case $id in
            arch|archlinux|manjaro|endeavouros|cachyos|garuda|artix) echo arch; return ;;
            debian|ubuntu|linuxmint|pop|elementary|zorin|kali|raspbian|mx|devuan) echo debian; return ;;
            fedora|rhel|centos|rocky|almalinux|nobara) echo fedora; return ;;
            opensuse*|suse|sles) echo suse; return ;;
            void) echo void; return ;;
            alpine|postmarketos) echo alpine; return ;;
            gentoo|funtoo) echo gentoo; return ;;
        esac
    done
    echo unknown
}

install_linux_deps() {
    case $1 in
        arch)
            as_root pacman -S --needed --noconfirm base-devel pkgconf curl git libxkbcommon libxkbcommon-x11 \
                wayland alsa-lib cmake clang libx11 libxcursor libxi libxrandr fontconfig libglvnd mesa vulkan-icd-loader xdg-desktop-portal ;;
        debian)
            as_root apt-get update
            as_root apt-get install -y build-essential pkg-config curl git libxkbcommon-dev libxkbcommon-x11-0 \
                libwayland-dev libasound2-dev cmake libclang-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev libfontconfig1-dev libgl1 libegl1 \
                libvulkan1 mesa-vulkan-drivers xdg-desktop-portal ;;
        fedora)
            as_root dnf install -y gcc gcc-c++ make pkgconf-pkg-config curl git libxkbcommon-devel libxkbcommon-x11 \
                wayland-devel alsa-lib-devel cmake clang-devel libX11-devel libXcursor-devel libXi-devel libXrandr-devel fontconfig-devel mesa-libGL \
                mesa-libEGL vulkan-loader mesa-vulkan-drivers xdg-desktop-portal ;;
        suse)
            as_root zypper --non-interactive install gcc gcc-c++ make pkgconf-pkg-config curl git libxkbcommon-devel \
                libxkbcommon-x11-0 wayland-devel alsa-devel cmake clang-devel libX11-devel libXcursor-devel libXi-devel libXrandr-devel \
                fontconfig-devel Mesa-libGL1 Mesa-libEGL1 libvulkan1 xdg-desktop-portal ;;
        void)
            as_root xbps-install -Sy base-devel pkg-config curl git libxkbcommon-devel libxkbcommon-x11 \
                wayland-devel alsa-lib-devel cmake clang-devel libX11-devel libXcursor-devel libXi-devel libXrandr-devel fontconfig-devel libglvnd \
                mesa-dri vulkan-loader xdg-desktop-portal ;;
        alpine)
            as_root apk add build-base pkgconf curl git libxkbcommon-dev libxkbcommon-x11 wayland-dev alsa-lib-dev cmake clang-dev linux-headers libx11-dev \
                libxcursor-dev libxi-dev libxrandr-dev fontconfig-dev mesa-gl mesa-egl mesa-dri-gallium \
                vulkan-loader xdg-desktop-portal ;;
        gentoo)
            as_root emerge --noreplace dev-vcs/git virtual/pkgconfig x11-libs/libxkbcommon dev-libs/wayland media-libs/alsa-lib dev-build/cmake llvm-core/clang \
                x11-libs/libX11 x11-libs/libXcursor x11-libs/libXi x11-libs/libXrandr media-libs/fontconfig \
                media-libs/mesa media-libs/vulkan-loader sys-apps/xdg-desktop-portal ;;
    esac
}

# ---- Rust --------------------------------------------------------------------------------
version_at_least() { # have want
    [[ $(printf '%s\n%s\n' "$2" "$1" | sort -t. -k1,1n -k2,2n | head -n1) == "$2" ]]
}
rust_ok() {
    local v
    v=$(cargo --version 2>/dev/null | awk '{print $2}') || return 1
    [[ -n $v ]] && version_at_least "$v" "$MIN_RUST"
}
ensure_rust() {
    [[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
    rust_ok && return 0
    if command -v rustup >/dev/null; then
        confirm "Rust $MIN_RUST+ is needed. Update the stable toolchain with rustup?" || die "update Rust, then run this again"
        run rustup toolchain install stable --profile minimal
        export RUSTUP_TOOLCHAIN=stable
    else
        confirm "Rust $MIN_RUST+ is needed. Install it with rustup (https://rustup.rs) for this user?" \
            || die "install Rust $MIN_RUST+, then run this again"
        local script
        script=$(mktemp)
        trap 'rm -f "$script"' RETURN
        run curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o "$script"
        run sh "$script" -y --profile minimal
        rm -f "$script"
        [[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
    fi
    ((dry)) || rust_ok || die "Rust $MIN_RUST+ is still not available"
}
build() {
    say "Building (this takes a while the first time)…"
    run cargo build --release --locked "${build_args[@]}" --manifest-path "$here/Cargo.toml" --target-dir "$here/target"
}

# ---- install -----------------------------------------------------------------------------
bin_dir="$HOME/.local/bin"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data_dir/applications/$APP.desktop"
icon="$data_dir/icons/hicolor/256x256/apps/$APP.png"
mac_app="$HOME/Applications/$NAME.app"

install_linux() {
    local family
    family=$(linux_family)
    case $family in
        immutable) unsupported "Immutable distributions aren't supported by this installer (the system is read-only)." ;;
        nix) install_nix; return ;;
        unknown) ((skip_deps)) || unsupported "This Linux distribution isn't supported by this installer." ;;
    esac
    if ((!skip_deps)); then
        say "Detected a $family system."
        if confirm "Install the system packages Acrux needs?"; then
            install_linux_deps "$family"
        else
            say "Skipping packages; the build fails if some are missing."
        fi
    fi
    ensure_rust
    # musl links statically by default, which can't load the graphics libraries.
    [[ $family == alpine ]] && export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=-crt-static"
    build
    run mkdir -p "$bin_dir" "$(dirname "$desktop")" "$(dirname "$icon")"
    run install -m 755 "$here/target/release/$APP" "$bin_dir/$APP"
    run install -m 644 "$here/assets/icon/$APP.png" "$icon"
    if ((dry)); then
        printf '  + write %s\n' "$desktop"
    else
        cat >"$desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
Comment=Claude Code, Codex, Antigravity, Kimi and local LLM agents
Exec="$bin_dir/$APP"
Icon=$APP
Terminal=false
Categories=Development;
Keywords=ai;agent;claude;codex;antigravity;kimi;ollama;
StartupWMClass=$APP
Actions=new-window;

[Desktop Action new-window]
Name=New Window
Exec="$bin_dir/$APP"
EOF
    fi
    run "$bin_dir/$APP" --restart
    say "Installed. Start it from your app menu or run: $bin_dir/$APP"
    [[ :$PATH: == *":$bin_dir:"* ]] || say "Add $bin_dir to your PATH to run '$APP' from a terminal."
}

install_nix() {
    [[ $APP == acrux-ai ]] || die "--testing is not available on NixOS yet"
    ((dry)) || command -v nix-env >/dev/null || die "nix-env was not found"
    say "Building with Nix (nix/default.nix) and adding it to your profile."
    run nix-env -f "$here/nix/default.nix" -i
    say "Installed. Start it from your app menu or run: $APP"
    say "If Nix says rustc is too old, point it at unstable:"
    say "  nix-env -f $here/nix/default.nix -i --arg pkgs 'import <nixpkgs-unstable> {}'"
}

install_macos() {
    xcode-select -p >/dev/null 2>&1 || die "Install Apple's command line tools first:  xcode-select --install"
    ensure_rust
    build
    local contents="$mac_app/Contents" version
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -n1)
    run mkdir -p "$contents/MacOS" "$contents/Resources"
    run install -m 755 "$here/target/release/$APP" "$contents/MacOS/$APP"
    if ((dry)); then
        printf '  + make %s and Info.plist\n' "$contents/Resources/$APP.icns"
    else
        local tmp set size
        tmp=$(mktemp -d)
        set="$tmp/icon.iconset"
        mkdir -p "$set"
        for size in 16 32 128 256; do
            sips -z $size $size "$here/assets/icon/$APP.png" --out "$set/icon_${size}x${size}.png" >/dev/null
        done
        iconutil -c icns "$set" -o "$contents/Resources/$APP.icns" || say "no app icon (iconutil failed)"
        rm -rf "$tmp"
        cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>io.github.chlebqowy.$APP</string>
  <key>CFBundleExecutable</key><string>$APP</string>
  <key>CFBundleIconFile</key><string>$APP</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
    fi
    run "$mac_app/Contents/MacOS/$APP" --restart
    say "Installed: $mac_app"
}

remove_all() {
    case $(uname -s) in
        Darwin) run rm -rf "$mac_app" ;;
        *)
            if [[ $(linux_family) == nix ]]; then run nix-env -e "$APP"
            else run rm -f "$bin_dir/$APP" "$desktop" "$icon"; fi ;;
    esac
    say "Removed. Your settings stay in the $APP config folder."
}

main() {
    check_mobile
    case $(uname -s) in
        Linux|Darwin) ;;
        MINGW*|MSYS*|CYGWIN*) die "On Windows run this in PowerShell instead:  powershell -ExecutionPolicy Bypass -File install.ps1" ;;
        *) unsupported "$(uname -s) isn't supported." ;;
    esac
    [[ $APP == acrux-ai ]] || say "This is $NAME: a separate app, Acrux is not touched."
    if ((uninstall)); then remove_all; return; fi
    case $(uname -m) in
        x86_64|amd64|aarch64|arm64) ;;
        *) die "Unsupported processor $(uname -m): Acrux supports x86_64 and aarch64." ;;
    esac
    if [[ $(uname -s) == Darwin ]]; then install_macos; else install_linux; fi
}

main
