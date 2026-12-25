# Acrux AI for NixOS (and Nix on Linux): `./install.sh`, or
#   nix-env -f nix/default.nix -i
# Needs rustc 1.95 or newer in `pkgs` (nixpkgs unstable if your channel is older).
{ pkgs ? import <nixpkgs> { } }:

let
  inherit (pkgs) lib;
  root = ../.;
  # Loaded with dlopen at run time by winit and wgpu.
  runtimeLibs = with pkgs; [
    libxkbcommon
    libGL
    vulkan-loader
    wayland
    fontconfig
    alsa-lib
    xorg.libX11
    xorg.libXcursor
    xorg.libXi
    xorg.libXrandr
  ];
in
pkgs.rustPlatform.buildRustPackage {
  pname = "acrux-ai";
  version = (lib.importTOML (root + "/Cargo.toml")).package.version;
  src = lib.cleanSourceWith {
    src = root;
    filter = path: type: !(builtins.elem (baseNameOf path) [ "target" "screenshots" ".git" ]);
  };
  cargoLock.lockFile = root + "/Cargo.lock";
  nativeBuildInputs = with pkgs; [ pkg-config makeWrapper copyDesktopItems cmake rustPlatform.bindgenHook ];
  # cmake is for whisper.cpp inside a crate, not for this folder.
  dontUseCmakeConfigure = true;
  buildInputs = runtimeLibs;
  # The tests need a config folder and fonts that the sandbox doesn't have.
  doCheck = false;
  desktopItems = [
    (pkgs.makeDesktopItem {
      name = "acrux-ai";
      desktopName = "Acrux AI";
      comment = "Antigravity, Claude Code, Codex and local LLM agents";
      exec = "acrux-ai";
      icon = "acrux-ai";
      categories = [ "Development" ];
      startupWMClass = "acrux-ai";
    })
  ];
  postInstall = ''
    install -Dm644 assets/icon/acrux-ai.png $out/share/icons/hicolor/256x256/apps/acrux-ai.png
    wrapProgram $out/bin/acrux-ai --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
  '';
  meta.mainProgram = "acrux-ai";
}
