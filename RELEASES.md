# Releases

Latest builds for the Sirius OS Harness apps.

| App | Channel | Assets |
| --- | --- | --- |
| **Altair Native** | [`latest-altair-native`](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-native) | `AltairNative-*.AppImage`, `.zsync` |
| **Deneb Electron** | [`latest-deneb-electron`](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-deneb-electron) | `Deneb-*.AppImage`, `.zsync` |
| **Vega GTK** | [`latest-vega-gtk`](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-vega-gtk) | `VegaGtk-*.AppImage`, `.zsync` |
| **Vega GTK 1.0** | [`v1.0.0`](https://github.com/jonathonp3/sirius-os-harness/releases/tag/v1.0.0) | `VegaGtk-1.0.0.AppImage`, `.zsync` |
| **Flatpak bundles** | [`latest-build`](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-build) | signed `.flatpak` bundles |

## Flatpak repositories

The repos are signed. Import the public key explicitly before adding them:

```bash
curl -fsSL -o /tmp/sirius-os-harness.gpg \
  https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg
```

```bash
# Altair Native
flatpak remote-add --user --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  altair-native https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo

# Deneb Electron
flatpak remote-add --user --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  deneb-electron https://jonathonp3.github.io/sirius-os-harness/deneb-electron/deneb-electron.flatpakrepo

# Vega GTK
flatpak remote-add --user --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  vega-gtk https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo
```

If a remote already exists, attach the key instead:

```bash
flatpak remote-modify --user --gpg-import=/tmp/sirius-os-harness.gpg altair-native
flatpak remote-modify --user --gpg-import=/tmp/sirius-os-harness.gpg deneb-electron
flatpak remote-modify --user --gpg-import=/tmp/sirius-os-harness.gpg vega-gtk
```

```bash
rm -f /tmp/sirius-os-harness.gpg
```

For a system-wide install, replace `--user` with `--system` and run the
`remote-add` / `remote-modify` commands with `sudo`.

## Update sources

Gearlever and AppImageUpdate use the embedded update information, which points at the matching release channel above.

- [Installation guide](docs/install.md)
- [Troubleshooting](docs/troubleshooting.md)
