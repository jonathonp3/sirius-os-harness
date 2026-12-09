# Releases

Latest builds for the Sirius OS Harness apps.

All AppImages are published to one consolidated release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

| App | Assets |
| --- | --- |
| **Altair Native** | `AltairNative-*.AppImage`, `.zsync` |
| **Deneb Electron** | `Deneb-*.AppImage`, `.zsync` |
| **Vega GTK** | `VegaGtk-*.AppImage`, `.zsync` |
| **Lyra Electron** | `Lyra-*.AppImage`, `.zsync` |

The legacy `latest-<product>` tags are no longer published to. Gearlever reads
GitHub's `/releases/latest` endpoint, which resolves to the consolidated
release, so a build published only to an app-specific tag is invisible to it.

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
