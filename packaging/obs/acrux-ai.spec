#
# spec file for package acrux-ai (openSUSE Build Service)
#
# Built from source with vendored crates (vendor.tar.zst).
#

%global debug_package %{nil}

Name:           acrux-ai
Version:        2.0.0
Release:        1%{?dist}
Summary:        Desktop workspace for coding agents
License:        MIT
URL:            https://github.com/Chlebqowy/acrux
Source0:        %{name}-%{version}.tar.gz
Source1:        vendor.tar.zst
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  pkg-config
BuildRequires:  zstd
BuildRequires:  desktop-file-utils
BuildRequires:  hicolor-icon-theme
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(x11)
BuildRequires:  pkgconfig(xcursor)
BuildRequires:  pkgconfig(xi)
BuildRequires:  pkgconfig(xrandr)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(alsa)
BuildRequires:  cmake
BuildRequires:  clang-devel

# winit and wgpu load these at runtime. Resolve providers in the target distro.
Requires:       libxkbcommon.so.0()(64bit), libwayland-client.so.0()(64bit)
Requires:       libX11.so.6()(64bit), libXcursor.so.1()(64bit), libXi.so.6()(64bit), libXrandr.so.2()(64bit)
Requires:       libGL.so.1()(64bit), libEGL.so.1()(64bit), libvulkan.so.1()(64bit)
Requires:       hicolor-icon-theme
Recommends:     xdg-desktop-portal

%description
Acrux AI is a desktop workspace for Antigravity, Claude Code, Codex, Kimi and
local LLM coding agents, with tabs, an inspector, a code editor, built-in
terminals, a file manager, usage analytics and embedded app tabs.

%prep
%autosetup -p1 -a1
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"

[env]
GGML_NATIVE = "OFF"
EOF

%build
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
cargo build --release --offline --locked -p acrux-ai --bins

%install
install -Dm755 target/release/acrux-ai "%{buildroot}%{_bindir}/acrux-ai"
install -Dm644 packaging/linux/acrux-ai.desktop "%{buildroot}%{_datadir}/applications/acrux-ai.desktop"
install -Dm644 assets/icon/acrux-ai.png "%{buildroot}%{_datadir}/icons/hicolor/256x256/apps/acrux-ai.png"
install -Dm755 packaging/restart-running.sh "%{buildroot}/usr/lib/acrux-ai/restart-running.sh"

%check
desktop-file-validate "%{buildroot}%{_datadir}/applications/acrux-ai.desktop"

%post
/usr/lib/acrux-ai/restart-running.sh

%files
%license LICENSE
%doc THIRD_PARTY_NOTICES.txt
%{_bindir}/acrux-ai
/usr/lib/acrux-ai
%{_datadir}/applications/acrux-ai.desktop
%{_datadir}/icons/hicolor/256x256/apps/acrux-ai.png

%changelog
* Mon Dec 28 2026 Chlebqowy <chlebqowy@protonmail.com> - 2.0.0-1
- GitHub and GitLab issues and pull requests in the Git tab, with agent
  insights, reviews at the lines of the diff, and fixes in the chat
- Several windows, each with its own tabs, that come back after a restart
- Git tabs take the folder worked in before and can be given another
- The Git tab has the same background as Files and Terminal

* Sun Dec 27 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.2.0-1
- /pet: a star spirit that reacts to your agents, can be petted and dragged,
  and comments on your work if you allow it, in a language you choose
- Dictate messages and have replies read aloud, also for a linked phone
- Build, run and test a project from .agents/tasks.json
- Font sets have a slot for extended characters, with Noto Sans SC built in

* Thu Dec 24 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.1.2-1
- Alpine font set (Barlow, Chakra Petch, Geist Mono), bundled
- Flat Nord app icon in Settings > Look
- Diff compares any two local or linked files or Git snapshots
- Sync the current branch and rebase with an agent from the Git viewer
- Fix falling snow drifts

* Thu Dec 24 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.1.1-1
- Paint falling snow in the background behind UI elements
- Remove extra bottom snow padding outside the chat composer and AI disclaimer

* Thu Dec 24 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.1.0-1
- Git commit graph tab with changed files, checkout, copy hash, and Git keyboard mode (Alt+H / /git-mode)
- Vertically tiled Diff viewer in the Editor
- Saved custom themes that fork stock themes without changing them
- Optional seasonal falling snow overlay in Settings > Look
- Isolated Linux sandbox for hosting paired phones
- Kimi K3.2 Flash default with effort levels and Antigravity NUX cards

* Tue Dec 22 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.0.2-1
- Interface scale: a 70-200% stepper in Settings > Look, replacing the four fixed sizes

* Mon Dec 21 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.0.1-1
- Claude Opus 5.6, Sonnet 5.6 and Gemini Helium
- The Claude Code letter and a fullscreen Codex Recap

* Sun Dec 20 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.0.0-1
- Release Acrux AI 1.0.0

* Sun Dec 13 2026 Chlebqowy <chlebqowy@protonmail.com> - 1.0.0~pre-1
- Initial OBS package for Acrux AI 1.0.0-pre
