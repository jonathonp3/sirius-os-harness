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
The AppImages do not contain llama.cpp or the model files.

Setting up the machine from nothing — llama.cpp, helpers, systemd unit, model — is covered step by step in [Install from scratch and update](setup-from-scratch.md).

## AppImage

Every app is published as an AppImage, all from one consolidated release:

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
# Vega GTK
./VegaGtk-<version>.AppImage --appimage-extract
./squashfs-root/usr/share/vega/setup-assets.sh

# Lyra Electron
./Lyra-<version>.AppImage --appimage-extract
./squashfs-root/resources/setup-assets.sh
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
