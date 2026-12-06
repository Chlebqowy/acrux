# The input tarball contains the staged binary packages' usr/ trees.
# Pass --define 'app_version X.Y.Z' to rpmbuild.
%global debug_package %{nil}

Name:           acrux-ai
Version:        %{app_version}
Release:        1
Summary:        Desktop workspace for coding agents
License:        LicenseRef-Acrux
URL:            https://github.com/Chlebqowy/acrux
Source0:        %{name}-%{version}-%{_arch}.tar.gz
ExclusiveArch:  x86_64 aarch64
BuildRequires:  desktop-file-utils
Requires:       libxkbcommon, libwayland-client, libX11, libXcursor, libXi, libXrandr
Requires:       libglvnd-glx, libglvnd-egl, vulkan-loader
Recommends:     mesa-dri-drivers, mesa-vulkan-drivers, xdg-desktop-portal

%description
A graphical workspace for Antigravity, Claude Code, Codex and local LLM agents.

%package -n meissa
Summary:        Terminal workspace for coding agents
License:        MIT AND LicenseRef-Acrux

%description -n meissa
A terminal workspace for coding agents, powered by the Acrux engine.

%install
mkdir -p "%{buildroot}"
tar -xzf "%{SOURCE0}" -C "%{buildroot}"

%check
desktop-file-validate "%{buildroot}%{_datadir}/applications/acrux-ai.desktop"
desktop-file-validate "%{buildroot}%{_datadir}/applications/meissa.desktop"

%files
%{_bindir}/acrux-ai
%{_datadir}/applications/acrux-ai.desktop
%{_datadir}/icons/hicolor/256x256/apps/acrux-ai.png

%files -n meissa
%license %{_datadir}/doc/meissa/LICENSE
%{_bindir}/meissa
%{_datadir}/applications/meissa.desktop
%{_datadir}/icons/hicolor/256x256/apps/meissa.png
