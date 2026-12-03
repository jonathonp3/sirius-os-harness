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

```bash
# Altair Native
flatpak remote-add --if-not-exists altair-native \
  https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo

# Deneb Electron
flatpak remote-add --if-not-exists deneb-electron \
  https://jonathonp3.github.io/sirius-os-harness/deneb-electron/deneb-electron.flatpakrepo

# Vega GTK
flatpak remote-add --if-not-exists vega-gtk \
  https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo
```

## Update sources

Gearlever and AppImageUpdate use the embedded update information, which points at the matching release channel above.

- [Installation guide](docs/install.md)
- [Troubleshooting](docs/troubleshooting.md)
