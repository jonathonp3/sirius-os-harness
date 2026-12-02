# Sirius OS Harness

Two native harness apps built on one shared Rust engine:

| App | Best for | Distribution |
| --- | --- | --- |
| **Altair Native** | DeepSeek and Kimi API chats | Flatpak, AppImage |
| **Local Harness GTK** | Local GGUF models through llama.cpp | Flatpak, AppImage |

The shared engine lives in `crates/harness-engine`. Apps own their UI, provider
selection, branding, and packaging.

---

## Install Altair Native

### 1. Add the Flathub remote

```bash
sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

### 2. Download the public GPG key

```bash
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg
```

### 3. Add the remote and import the key

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  altair-native https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo
```

### 4. Install Altair

```bash
flatpak install --system -y altair-native org.siriusos.Altair.Native
```

### 5. Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

---

## Install Local Harness GTK

### 1. Add the Flathub remote

```bash
sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

### 2. Download the public GPG key

Skip this if you already completed the Altair install.

```bash
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg
```

### 3. Add the remote and import the key

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  local-harness-gtk https://jonathonp3.github.io/sirius-os-harness/local-harness-gtk/local-harness-gtk.flatpakrepo
```

### 4. Install Local Harness GTK

```bash
flatpak install --system -y local-harness-gtk org.jonathonp3.LocalHarness.Gtk
```

### 5. Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

GNOME Software can install and update both apps from these remotes. AppStream
metadata is included in each Flatpak.

---

## Features

### Altair Native

- DeepSeek and Kimi providers with provider/model switching.
- Native desktop shell with workspaces and searchable session history.
- Pin, rename, delete, export chats as Markdown, JSON, HTML, or text.
- Streaming Markdown responses, reasoning display, and tool cards.
- MCP connections, tool approval prompts, and “Until done” approvals.
- File and image attachments.
- Built-in check-for-updates flow.
- Flatpak and AppImage builds.

### Local Harness GTK

- Native GTK4 and libadwaita app; no local web server required.
- Local llama.cpp GGUF models, active-model highlighting, and model restart.
- Hugging Face GGUF search, file selection, download progress, and cancel.
- Sessions sidebar with search, pin, rename, delete, and Markdown/text export.
- Streaming Markdown with headings, lists, links, inline code, and fenced code
  blocks styled with the Golden Sand palette.
- Temporary “Thinking…” block that is removed when the final answer arrives.
- Stop button that aborts the active agent task immediately.
- Approvals with **Deny**, **Until done**, and **Approve**.
- MCP server and tool browser, including reload and failure reporting.
- Skills and plugins toggles that persist across launches.
- Spell checking with libspelling.
- Themes: System, Light, Dark, Sepia, Solarized Dark, and Solarized Light
  (Golden Sand).
- Font, text-size, screen-size, Help, diagnostics, and copyable settings.
- Flatpak and AppImage builds.

---

## AppImage downloads

### Altair Native

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-desktop
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-desktop
File:        Altair-*.AppImage
```

### Local Harness GTK

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-gtk
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-gtk
File:        LocalHarnessGtk-*.AppImage
```

Both AppImages embed GitHub zsync update information and publish matching
`.zsync` assets, so Gearlever and AppImageUpdate can update them in place.

---

## Requirements

- **Altair Native:** a DeepSeek or Kimi API key.
- **Local Harness GTK:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.
- Both Flatpaks use the GNOME 51 runtime and the shared signing key above.

Model switching in Local Harness GTK uses
`~/.local/bin/local-harness-modelctl`, which restarts the user
`llama-server` service and waits for `/health`.

---

## Documentation

- [Installation](docs/install.md)
- [Feature guide](docs/features.md)
- [Models and providers](docs/models.md)
- [Troubleshooting](docs/troubleshooting.md)

## Development

```bash
cargo check
cargo test
cargo build --release -p local-harness-gtk
```

Flatpak manifests:

```text
apps/altair/flatpak-native/org.siriusos.Altair.Native.yml
apps/local-harness-gtk/flatpak.yml
```

AppImage packaging:

```text
apps/local-harness-gtk/packaging/package-appimage.sh
apps/altair/desktop/scripts/package-appimage.sh
```

## Repository layout

```text
crates/harness-engine/   shared engine primitives
crates/harness-server/   optional web/API host
apps/altair/             Altair desktop app
apps/local-harness-gtk/  native GTK app
apps/local-harness/      legacy local web app
docs/                    current install and usage docs
```
