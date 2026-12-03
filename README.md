# Sirius OS Harness

Three harness apps built on one shared Rust engine:

| App | Best for | Runtime | Distribution |
| --- | --- | --- | --- |
| **Altair GTK** | DeepSeek and Kimi API chats | Native GTK4 | Flatpak, AppImage |
| **Deneb Electron** | DeepSeek and Kimi API chats | Electron shell | Flatpak, AppImage |
| **Vega GTK** | Local GGUF models through llama.cpp | Native GTK4 | Flatpak, AppImage |

The shared engine lives in `crates/harness-engine`. Apps own their UI, provider
selection, branding, and packaging.

## Vega GTK

| Light | Golden Sand | Dark |
| --- | --- | --- |
| ![Vega GTK light](docs/images/vega-light.png) | ![Vega GTK Golden Sand](docs/images/vega-golden-sand.png) | ![Vega GTK dark](docs/images/vega-dark.png) |

Vega GTK keeps the chat surface first: inline tool cards, reasoning, Markdown,
per-message actions, and a single four-card tool history.

---

## Install Altair GTK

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
  altair-gtk https://jonathonp3.github.io/sirius-os-harness/altair-gtk/altair-gtk.flatpakrepo
```

### 4. Install Altair GTK

```bash
flatpak install --system -y altair-gtk org.siriusos.Altair.Gtk
```

### 5. Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

---

## Install Deneb Electron

Deneb Electron uses the same API providers and shared engine as Altair GTK, but
ships as an Electron shell.

### 1. Add the remote and import the key

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  deneb-electron https://jonathonp3.github.io/sirius-os-harness/deneb-electron/deneb-electron.flatpakrepo
```

### 2. Install Deneb Electron

```bash
flatpak install --system -y deneb-electron org.siriusos.Deneb.Electron
```

---

## Install Vega GTK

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
  vega-gtk https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo
```

### 4. Install Vega GTK

```bash
flatpak install --system -y vega-gtk org.jonathonp3.Vega.Gtk
```

### 5. Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

GNOME Software can install and update both apps from these remotes. AppStream
metadata is included in each Flatpak.

---

## Features

### Altair GTK

- DeepSeek and Kimi providers with provider/model switching.
- Native desktop shell with workspaces and searchable session history.
- Pin, rename, delete, export chats as Markdown, JSON, HTML, or text.
- Streaming Markdown responses, reasoning display, and tool cards.
- MCP connections, tool approval prompts, and “Until done” approvals.
- File and image attachments.
- Built-in check-for-updates flow.
- Flatpak and AppImage builds.

### Deneb Electron

- Electron shell over the shared Altair backend and API providers.
- DeepSeek and Kimi profiles, sessions, workspaces, and attachments.
- Markdown chat, tool cards, approvals, MCP panels, and exports.
- Flatpak and AppImage builds, kept separate from the native GTK clients.

### Vega GTK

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
- Themes: System, Light, Dark, Sepia, Golden Sand, and Xterm.
- Font, text-size, screen-size, Help, diagnostics, and copyable settings.
- Flatpak and AppImage builds.

---

## AppImage downloads

### Altair GTK

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-gtk
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-altair-gtk
File:        AltairGtk-*.AppImage
```

### Deneb Electron

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-deneb-electron
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-deneb-electron
File:        Deneb-*.AppImage
```

### Vega GTK

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-vega-gtk
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-vega-gtk
File:        VegaGtk-*.AppImage
```

All AppImages embed GitHub zsync update information and publish matching
`.zsync` assets, so Gearlever and AppImageUpdate can update them in place.

---

## Requirements

- **Altair GTK:** a DeepSeek or Kimi API key.
- **Deneb Electron:** the same API key and the Altair Flatpak backend.
- **Vega GTK:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.
- All Flatpaks use the shared signing key above; the GTK apps use GNOME 51.

Model switching in Vega GTK uses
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
cargo build --release -p vega-gtk
```

Flatpak manifests:

```text
apps/altair-gtk/flatpak.yml
apps/altair/flatpak-native/org.siriusos.Deneb.Electron.yml
apps/vega-gtk/flatpak.yml
```

AppImage packaging:

```text
apps/vega-gtk/packaging/package-appimage.sh
apps/altair/desktop/scripts/package-appimage.sh
```

## Repository layout

```text
crates/harness-engine/   shared engine primitives
crates/harness-server/   optional web/API host
apps/altair-gtk/         Altair GTK, native API client
apps/altair/             Deneb Electron shell and shared Altair backend
apps/vega-gtk/           Vega GTK, native local-model client
apps/local-harness/      legacy local web app
docs/                    current install and usage docs
```
