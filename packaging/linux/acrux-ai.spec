# The input tarball contains the staged binary packages' usr/ trees.
# Pass --define 'app_version X.Y.Z' to rpmbuild. package_suffix is optional.
%global debug_package %{nil}

Name:           acrux-ai
Version:        %{app_version}
Release:        1%{?package_suffix}
Summary:        Desktop workspace for coding agents
License:        MIT
URL:            https://github.com/Chlebqowy/acrux
Source0:        %{name}-%{version}-%{_arch}.tar.gz
ExclusiveArch:  x86_64 aarch64
BuildRequires:  desktop-file-utils
# winit and wgpu load these at runtime. Resolve providers in the target distro.
Requires:       libxkbcommon.so.0()(64bit), libwayland-client.so.0()(64bit)
Requires:       libX11.so.6()(64bit), libXcursor.so.1()(64bit), libXi.so.6()(64bit), libXrandr.so.2()(64bit)
Requires:       libGL.so.1()(64bit), libEGL.so.1()(64bit), libvulkan.so.1()(64bit)
Recommends:     xdg-desktop-portal

%description
A graphical workspace for Antigravity, Claude Code, Codex and local LLM agents.

%install
mkdir -p "%{buildroot}"
tar -xzf "%{SOURCE0}" -C "%{buildroot}"

%check
desktop-file-validate "%{buildroot}%{_datadir}/applications/acrux-ai.desktop"

%post
/usr/lib/acrux-ai/restart-running.sh

%files
%license %{_datadir}/doc/acrux-ai/LICENSE
%doc %{_datadir}/doc/acrux-ai/THIRD_PARTY_NOTICES.txt
%{_bindir}/acrux-ai
/usr/lib/acrux-ai
%{_datadir}/applications/acrux-ai.desktop
%{_datadir}/icons/hicolor/256x256/apps/acrux-ai.png
