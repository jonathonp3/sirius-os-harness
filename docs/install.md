# Installation

Current repository:

```text
https://github.com/jonathonp3/sirius-os-harness
```

Two apps are published:

```text
Altair Native          org.siriusos.Altair.Native
Local Harness GTK      org.jonathonp3.LocalHarness.Gtk
```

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

### Local Harness GTK

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  local-harness-gtk https://jonathonp3.github.io/sirius-os-harness/local-harness-gtk/local-harness-gtk.flatpakrepo

flatpak install --system -y local-harness-gtk org.jonathonp3.LocalHarness.Gtk
```

### Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

Both remotes are signed and expose AppStream metadata to GNOME Software.

### Update

```bash
flatpak update --system org.siriusos.Altair.Native
flatpak update --system org.jonathonp3.LocalHarness.Gtk
```

### Uninstall

```bash
flatpak uninstall --system org.siriusos.Altair.Native
flatpak uninstall --system org.jonathonp3.LocalHarness.Gtk
```

## AppImage

### Altair Native

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-desktop
```

### Local Harness GTK

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-gtk
```

Both AppImages embed GitHub zsync update information and publish a matching
`.AppImage.zsync` asset.

### Gearlever

Use:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-desktop | latest-gtk
File:        Altair-*.AppImage | LocalHarnessGtk-*.AppImage
```

### Local AppImage

After downloading:

```bash
chmod +x ~/Downloads/LocalHarnessGtk-*.AppImage
~/Downloads/LocalHarnessGtk-*.AppImage
```

## Requirements

- **Altair Native:** DeepSeek or Kimi API access.
- **Local Harness GTK:** a running `llama-server` at
  `http://127.0.0.1:8080`, GGUF files in
  `~/.local/share/llama.cpp/models`, and
  `~/.local/bin/local-harness-modelctl`.

Check the local model service:

```bash
systemctl --user status llama-server
curl -sS http://127.0.0.1:8080/health
```

## Source build

```bash
cargo build --release -p local-harness-gtk
```

The GTK build needs development headers for GTK4, libadwaita, GtkSourceView 5,
and libspelling.

## Related

- [Features](features.md)
- [Models and providers](models.md)
- [Troubleshooting](troubleshooting.md)
