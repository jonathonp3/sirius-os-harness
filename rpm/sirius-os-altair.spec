%global debug_package %{nil}

# Replaced by scripts/build-srpm-altair.sh. The source tarball keeps the raw
# app version; RPM Version must not contain a hyphen.
%global _altair_source_version @ALTAIR_VERSION@
%global _altair_rpm_version %(echo %{_altair_source_version} | tr '-' '.')

Name:           sirius-os-altair
Version:        %{_altair_rpm_version}
Release:        1%{?dist}
Summary:        Native GTK4 API client for Sirius OS Harness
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

Source0:        sirius-os-altair-%{_altair_source_version}.tar.gz
Source1:        sirius-os-altair-%{_altair_source_version}-vendor.tar.xz

%description
Altair is the native GTK4 and libadwaita API client in the Sirius OS Harness
family. It provides profiles, workspaces, sessions, Markdown chat, attachments,
exports, approvals, MCP tools, and local feedback for DeepSeek, Kimi, and
OpenAI-compatible providers.

This package installs the Altair binary, desktop entry, icon, AppStream
metadata, license, and README. Spell checking uses the system Hunspell English
dictionaries and the Fedora GTK4/libadwaita/GtkSourceView/libspelling stack.

%prep
%setup -q -n sirius-os-altair-%{_altair_source_version}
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
cargo build --release --locked --offline -p altair

%install
install -Dpm0755 target/release/altair %{buildroot}%{_bindir}/altair
install -Dpm0644 apps/altair/packaging/org.siriusos.Altair.desktop \
  %{buildroot}%{_datadir}/applications/org.siriusos.Altair.desktop
install -Dpm0644 apps/altair/packaging/org.siriusos.Altair.png \
  %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/org.siriusos.Altair.png
install -Dpm0644 apps/altair/packaging/org.siriusos.Altair.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.siriusos.Altair.metainfo.xml

%post
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%postun
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%files
%{_bindir}/altair
%{_datadir}/applications/org.siriusos.Altair.desktop
%{_datadir}/icons/hicolor/512x512/apps/org.siriusos.Altair.png
%{_datadir}/metainfo/org.siriusos.Altair.metainfo.xml
%license LICENSE
%doc README.md

%changelog
* Wed Dec 30 2026 Jonathon P <jonathon@sirius-os> - 0.4.32-1
- Add the initial COPR RPM for Wolf-OS.
- Build with vendored Cargo dependencies for offline COPR builds.
- Use the system GTK4/libadwaita/GtkSourceView/libspelling/ICU stack and
  Hunspell English dictionaries.
