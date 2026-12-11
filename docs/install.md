# Installation

Current repository:

```text
https://github.com/jonathonp3/sirius-os-harness
```

Four apps are published:

```text
Altair Native           org.siriusos.Altair.Native
Deneb Electron          org.siriusos.Deneb.Electron
Vega GTK                org.jonathonp3.Vega.Gtk
Lyra Electron           org.siriusos.Lyra.Electron
```

## Before installing Vega GTK or Lyra Electron

Both local-model apps require the host-side llama.cpp service, model store, and
model helper. Complete [Prerequisites and host setup](prerequisites.md) first.
The Flatpak does not contain llama.cpp or the model files.

## Flatpak

### Add Flathub and the signing key

```bash
sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg
```

### Altair Native

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  altair-native https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo

flatpak install --system -y altair-native org.siriusos.Altair.Native
```

### Deneb Electron

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  deneb-electron https://jonathonp3.github.io/sirius-os-harness/deneb-electron/deneb-electron.flatpakrepo

flatpak install --system -y deneb-electron org.siriusos.Deneb.Electron
```

### Vega GTK

**First step:** complete
[Prerequisites and host setup](prerequisites.md), including the
`llama-server` user service at `127.0.0.1:8080`.

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  vega-gtk https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo

flatpak install --system -y vega-gtk org.jonathonp3.Vega.Gtk
```

### Lyra Electron

**First step:** complete
[Prerequisites and host setup](prerequisites.md), including the
`llama-server` user service at `127.0.0.1:8080`.

Lyra is installed from the signed house repository described in
[Prerequisites and host setup](prerequisites.md):

```bash
flatpak install --user house-lyra org.siriusos.Lyra.Electron
flatpak run org.siriusos.Lyra.Electron
```

### Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

The published remotes are signed and expose AppStream metadata to GNOME
Software.

### Update

```bash
flatpak update --system org.siriusos.Deneb.Electron
flatpak update --system org.jonathonp3.Vega.Gtk
flatpak update --user org.siriusos.Lyra.Electron
```

### Uninstall

```bash
flatpak uninstall --system org.siriusos.Deneb.Electron
flatpak uninstall --system org.jonathonp3.Vega.Gtk
flatpak uninstall --user org.siriusos.Lyra.Electron
```

## AppImage

Every AppImage is published to one consolidated release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

It carries the current build of each product:

```text
Deneb-<version>.AppImage
VegaGtk-<version>.AppImage
Lyra-<version>.AppImage
AltairNative-<version>.AppImage
```

The published AppImages embed GitHub zsync update information and a matching
`.AppImage.zsync` asset. They do not self-update without Gearlever,
AppImageUpdate, or another AppImage update tool.

### Gearlever

Use:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest
File:        Deneb-*.AppImage | VegaGtk-*.AppImage | Lyra-*.AppImage
```

### Local AppImage

After downloading:

```bash
chmod +x ~/Downloads/VegaGtk-*.AppImage
~/Downloads/VegaGtk-*.AppImage
```

## Requirements

- **Deneb Electron:** DeepSeek or Kimi API access.
- **Vega GTK:** a running `llama-server` at
  `http://127.0.0.1:8080`, GGUF files in
  `~/.local/share/llama.cpp/models`, and
  `~/.local/bin/sirius-harness-modelctl`.
- **Lyra Electron:** the same local `llama-server`, GGUF models, and
  `sirius-harness-modelctl` helper as Vega GTK.

Vega GTK and Lyra Electron each ship the same `setup-assets.sh`, because either
one may be the first thing installed on a machine. Run the one that belongs to
the app you installed; both install the identical shared service, so running
both is harmless and neither overwrites a local edit.

```bash
# AppImage: extract, then run the script from inside it
./VegaGtk-<version>.AppImage --appimage-extract
./squashfs-root/usr/share/vega/setup-assets.sh

./Lyra-<version>.AppImage --appimage-extract
./squashfs-root/resources/setup-assets.sh

# Flatpak, Lyra Electron
flatpak run --command=setup-assets.sh org.siriusos.Lyra.Electron

# Flatpak, Vega GTK: the script ships under /app/share/vega rather than on PATH
flatpak run --command=sh org.siriusos.Vega.Gtk \
  /app/share/vega/setup-assets.sh
```

Lyra bundles its helpers from Vega's source directory at build time rather than
keeping a second copy, so the two apps cannot drift apart.

Check the local model service:

```bash
systemctl --user status llama-server
curl -sS http://127.0.0.1:8080/health
```

## Source build

```bash
cargo build --release -p vega-gtk
```

The GTK build needs development headers for GTK4, libadwaita, GtkSourceView 5,
and libspelling.

## Related

- [Features](features.md)
- [Models and providers](models.md)
- [Troubleshooting](troubleshooting.md)
