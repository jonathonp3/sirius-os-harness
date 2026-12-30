%global debug_package %{nil}

# Replaced by scripts/build-srpm-vega.sh. The source tarball keeps the raw
# app version; RPM Version must not contain a hyphen.
%global _vega_source_version @VEGA_VERSION@
%global _vega_rpm_version %(echo %{_vega_source_version} | tr '-' '.')

Name:           sirius-os-vega
Version:        %{_vega_rpm_version}
Release:        1%{?dist}
Summary:        Native local GGUF model client for Sirius OS Harness
License:        MIT
URL:            https://github.com/jonathonp3/sirius-os-harness
BuildArch:      x86_64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  make
BuildRequires:  binutils
BuildRequires:  pkgconf-pkg-config
BuildRequires:  gtk4-devel
BuildRequires:  libadwaita-devel
BuildRequires:  gtksourceview5-devel
BuildRequires:  libspelling-devel
BuildRequires:  libicu-devel

Requires:       gtk4
Requires:       libadwaita
Requires:       gtksourceview5
Requires:       libspelling
Requires:       libicu
Requires:       hunspell-en
Requires:       python3
Requires:       systemd
Recommends:     llama-cpp

Source0:        sirius-os-vega-%{_vega_source_version}.tar.gz
Source1:        sirius-os-vega-%{_vega_source_version}-vendor.tar.xz

%description
Vega is the native GTK4 and libadwaita local-model client in the Sirius OS
Harness family. It runs GGUF models through a local llama.cpp server, manages
model selection and the user llama-server service, and provides profiles,
workspaces, sessions, Markdown chat, tools, approvals, plugins, skills, and
local feedback.

This package installs the Vega binary, its model/plugin/skill assets,
sirius-runner, the setup-assets helper, desktop entry, icon, AppStream metadata,
license, and README. A local llama.cpp server remains an external prerequisite.

%prep
%setup -q -n sirius-os-vega-%{_vega_source_version}
tar -xJf %{SOURCE1}
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
export CARGO_NET_OFFLINE=true
cargo build --release --locked --offline -p vega -p harness-runner

%install
install -Dpm0755 target/release/vega %{buildroot}%{_bindir}/vega
install -d %{buildroot}%{_datadir}/vega
cp -a apps/vega/assets %{buildroot}%{_datadir}/vega/assets
install -Dpm0755 target/release/sirius-runner \
  %{buildroot}%{_datadir}/vega/assets/helpers/sirius-runner
install -Dpm0755 apps/vega/packaging/setup-assets.sh \
  %{buildroot}%{_datadir}/vega/setup-assets.sh
chmod -R a+rX %{buildroot}%{_datadir}/vega

install -Dpm0644 apps/vega/packaging/org.siriusos.Vega.desktop \
  %{buildroot}%{_datadir}/applications/org.siriusos.Vega.desktop
install -Dpm0644 apps/vega/packaging/org.siriusos.Vega.png \
  %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/org.siriusos.Vega.png
install -Dpm0644 apps/vega/packaging/org.siriusos.Vega.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.siriusos.Vega.metainfo.xml

%post
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%postun
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%files
%{_bindir}/vega
%{_datadir}/vega
%{_datadir}/applications/org.siriusos.Vega.desktop
%{_datadir}/icons/hicolor/512x512/apps/org.siriusos.Vega.png
%{_datadir}/metainfo/org.siriusos.Vega.metainfo.xml
%license LICENSE
%doc README.md

%changelog
* Wed Dec 30 2026 Jonathon P <jonathon@sirius-os> - 1.2.71-1
- Add the initial COPR RPM for Wolf-OS.
- Build with vendored Cargo dependencies for offline COPR builds.
- Include Vega's assets, sirius-runner, and setup-assets helper alongside the
  native binary.
