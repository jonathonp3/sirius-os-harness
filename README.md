# Sirius OS Harness

Current multi-PC setup and resume context: [Handoff](docs/HANDOFF.md).

Four harness apps built on one shared Rust engine:

| App | Best for | Runtime | Distribution |
| --- | --- | --- | --- |
| **Altair Native** | GNOME-first API client — DeepSeek, Kimi, and OpenAI ChatGPT | GTK4 + libadwaita | Flatpak, AppImage |
| **Vega GTK** | GNOME-first local client — GGUF models through llama.cpp | GTK4 + libadwaita | Flatpak, AppImage |
| **Deneb Electron** | Cross-desktop API client — the same providers outside GNOME | Electron shell | Flatpak, AppImage |
| **Lyra Electron** | Cross-desktop local client — GGUF models through llama.cpp | Electron shell | Flatpak, AppImage |

The shared engine lives in `crates/harness-engine`. Apps own their UI, provider
selection, branding, and packaging.

## Before installing Vega GTK or Lyra Electron

Vega GTK and Lyra Electron need a local llama.cpp server at
`http://127.0.0.1:8080`; installing the app does not provide the model runtime.
Complete [Prerequisites and host setup](docs/prerequisites.md) first.

## Which app should I use?

- **On GNOME:** use **Altair Native** for API chats and **Vega GTK** for local
  models. Both use GTK4 and libadwaita, native header bars, GNOME file pickers,
  and Flatpak portals.
- **Outside GNOME, or on Windows/macOS:** use **Deneb Electron**. It runs the
  same engine and providers but is intentionally desktop-agnostic rather than
  trying to imitate a native GNOME app.
- **Outside GNOME with local models:** use **Lyra Electron**. It keeps Deneb's
  interface but enables the local llama.cpp provider and hides remote providers.

## One app family

The four apps share the same crescent-orbit icon geometry. Each has its own
palette so it stays recognizable in a dock, launcher, or window list.

| App | Icon | Palette |
| --- | --- | --- |
| **Altair Native** | <img src="docs/images/altair-icon.png" width="96" alt="Altair Native icon"> | Teal / coral / blue-violet |
| **Vega GTK** | <img src="docs/images/vega-icon.png" width="96" alt="Vega GTK icon"> | Blue / gold / green |
| **Deneb Electron** | <img src="docs/images/deneb-icon.png" width="96" alt="Deneb Electron icon"> | Violet / cyan / pink-peach |
| **Lyra Electron** | <img src="docs/images/lyra-icon.png" width="96" alt="Lyra Electron icon"> | Plum / pink / amber / aqua |

The icons were composed with PhotoCraft and are kept as editable PSD, SVG, PNG,
and JSON sources in [assets/icons](assets/icons/):

```text
Altair   teal field, mint crescent, coral ring, blue-violet orb
Vega     blue field, white crescent, gold ring, green-gold orb
Deneb    violet field, ivory crescent, cyan ring, pink-peach orb
Lyra     plum field, ivory crescent, amber ring, aqua-gold orb
```

- [Altair icon sources](assets/icons/altair/)
- [Vega icon sources](assets/icons/vega/)
- [Deneb icon sources](assets/icons/deneb/)
- [Lyra icon sources](assets/icons/lyra/)

## Releases

[**Open the releases page →**](RELEASES.md)

| App | Latest channel |
| --- | --- |
| **Altair Native** | [latest-altair-native](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-native) |
| **Deneb Electron** | [latest-deneb-electron](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-deneb-electron) |
| **Vega GTK** | [latest-vega-gtk](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-vega-gtk) |
| **Lyra Electron** | [latest-lyra-electron](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-lyra-electron) |

Current app builds are **Altair Native 0.3.0** and **Deneb Electron 0.3.0**.
The app-specific release tags above contain only the latest 0.3.0 AppImage,
zsync, and Flatpak assets.

| Artifact | SHA-256 |
| --- | --- |
| `AltairNative-0.3.0.AppImage` | `b3667bcf3744445650d63a7d42119b79a38e8d82a153083436f23e55b7352b81` |
| `AltairNative-0.3.0.flatpak` | `53a3e7e656a7be0a15e49c2428547022666ccd06bf56e3df41714c2192fa86eb` |
| `Deneb-0.3.0.AppImage` | `41589b8dcd2286a6ceca7ad520f146556ef1750e3cc26ad3322cc827b13d1a8f` |
| `Deneb-0.3.0.flatpak` | `b2cd896c5ed2e5ad29751549dc4d7f49748bc85565ea99177568374d6bde19db` |

Full provider-manager, keychain, ordering, discovery, and packaging notes:
[Provider manager and current app state](docs/provider-manager.md).

## Vega GTK

| Light | Golden Sand | Dark |
| --- | --- | --- |
| ![Vega GTK light](docs/images/vega-light.png) | ![Vega GTK Golden Sand](docs/images/vega-golden-sand.png) | ![Vega GTK dark](docs/images/vega-dark.png) |

Vega GTK keeps the chat surface first: inline tool cards, reasoning, Markdown,
per-message actions, and a single four-card tool history.

## Lyra Electron

![Lyra Electron](docs/images/lyra-electron.png)

Lyra Electron brings Vega's local-model workflow to the Deneb Electron
interface. The local llama.cpp provider is the only provider shown; the
settings panel has no API-key or billing sections.

- **Models:** select an installed GGUF, confirm in an 8-second dialog, and
  **Save and restart** to switch llama-server and Lyra.
- **Hugging Face:** search GGUF repositories, inspect files, install, and watch
  download progress.
- **Local only:** `http://127.0.0.1:8080`, remote providers hidden.

**Why local only:** Lyra is the Electron equivalent of Vega. It deliberately
omits remote-provider, API-key, secrets, and billing UI so a local-model user
gets a focused offline workspace without accidental cloud configuration.

---

## Shared engine

`crates/harness-engine` supports both provider modes through the same agent
loop and tool layer:

- **Remote:** OpenAI-compatible providers (DeepSeek, Kimi, OpenAI, OpenRouter,
  Gemini, Grok, and custom endpoints), selected by `providers.rs`.
- **Local:** a `llama.cpp` OpenAI-compatible endpoint, with `remote: false` and
  the local tool policy used by Vega and Lyra.

The app owns which providers are visible; the engine does not hard-code an app
to one provider family.

## Custom providers and API keys

Altair Native and Deneb Electron both expose a provider manager:

- Altair: **Providers** in the header, or **Settings → Model providers**
- Deneb: **Settings → Model providers**

The manager supports custom OpenAI-compatible endpoints, multiple models per
provider, API keys in the desktop Secret Service keychain, model discovery
(`GET /models`), checkbox selection, search, ordering, deletion, and an
OpenRouter gateway preset.

API keys are **not** stored in `models.json`. A blank key field keeps the saved
key. The API protocol is currently limited to OpenAI Chat Completions.

For the complete behavior, storage paths, known limitations, and the
`openrouter/auto` setup, see [Provider manager and current app state](docs/provider-manager.md).

## Install Altair Native

Altair Native is the GNOME-first API client: GTK4, libadwaita, native header
bars, GNOME file pickers, and Flatpak integration.

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  altair-native https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo
flatpak install --system -y altair-native org.siriusos.Altair.Native
```

---

## Install Deneb Electron

Deneb Electron is the cross-desktop API client built on the shared Harness
engine. It targets Windows, macOS, and Linux rather than a single desktop, so it
does not use GTK or libadwaita.

### 1. Add the remote and import the key

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  deneb-electron https://jonathonp3.github.io/sirius-os-harness/deneb-electron/deneb-electron.flatpakrepo
```

### 2. Install the Electron base

Deneb's Flatpak uses the Electron base runtime. Install it from Flathub before
installing Deneb:

```bash
flatpak install flathub org.electronjs.Electron2.BaseApp/x86_64/25.08
```

### 3. Install Deneb Electron

```bash
flatpak install --system -y deneb-electron org.siriusos.Deneb.Electron
```

---

## Install Lyra Electron

Lyra Electron is the local-model Electron client. A Flatpak bundle and AppImage
are produced from the same release.

### 1. Set up the prerequisites

Complete [Prerequisites and host setup](docs/prerequisites.md) first, including
the `llama-server` user service and model store.

### 2. Install from the signed house repository

```bash
flatpak install --user house-lyra org.siriusos.Lyra.Electron
flatpak run org.siriusos.Lyra.Electron
```

The bundled runtime expects a `llama-server` on `127.0.0.1:8080`. Use Vega's
model helpers or start the user service before the first chat.

---

## Install Vega GTK

Vega GTK is the GNOME-first local client: GTK4, libadwaita, llama.cpp models,
and the Golden Sand theme alongside the terminal themes.

### 1. Set up the prerequisites

Complete [Prerequisites and host setup](docs/prerequisites.md) first. Vega
requires the `llama-server` user service at `127.0.0.1:8080` and
`~/.local/bin/sirius-harness-modelctl`.

### 2. Add the Flathub remote

```bash
sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

### 3. Download the public GPG key

Skip this if you already added the Sirius signing key for another app.

```bash
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg
```

### 4. Add the remote and import the key

```bash
sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  vega-gtk https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo
```

### 5. Install Vega GTK

```bash
flatpak install --system -y vega-gtk org.jonathonp3.Vega.Gtk
```

### 6. Clean up

```bash
rm /tmp/sirius-os-harness.gpg
```

GNOME Software can install and update both apps from these remotes. AppStream
metadata is included in each Flatpak.

---

## Features

### Altair Native

- Native GTK4 and libadwaita API client for DeepSeek, Kimi, and OpenAI ChatGPT.
- Profiles, workspaces, searchable sessions, attachments, and exports.
- Streaming Markdown, inline tool cards, approvals, and MCP panels.
- Flatpak and AppImage builds.

### Deneb Electron

- Electron shell over the bundled Harness backend and API providers.
- DeepSeek, Kimi, and OpenAI ChatGPT profiles, sessions, workspaces, and attachments.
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

### Lyra Electron

- Electron shell using the Deneb interface for local llama.cpp models.
- Settings model picker with an 8-second confirmation and save/restart.
- Hugging Face GGUF search, file listing, install, and download progress.
- No API-key, secrets, or billing UI; the local provider is the only provider.
- Flatpak and AppImage builds.

---

## AppImage downloads

### Altair Native

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-native
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-altair-native
File:        AltairNative-*.AppImage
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

### Lyra Electron

Latest release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-lyra-electron
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest-lyra-electron
File:        Lyra-*.AppImage
```

All AppImages embed GitHub zsync update information and publish matching
`.zsync` assets, so Gearlever and AppImageUpdate can update them in place.
They do not self-update without one of those external tools.

---

## Requirements

- **Altair Native:** a DeepSeek, Kimi, or OpenAI API key.
- **Deneb Electron:** a DeepSeek, Kimi, or OpenAI API key. The Harness backend is bundled.
- **Vega GTK:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.
- **Lyra Electron:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.
- All Flatpaks use the shared signing key above. The GTK apps target the
  `org.gnome.Platform`/`org.gnome.Sdk` Flatpak runtime version `51`.

Model switching in Vega GTK uses
`~/.local/bin/sirius-harness-modelctl`, which restarts the user
`llama-server` service and waits for `/health`.

---

## Vega helper setup

Install the model helpers, MCP examples, plugins, and skills for the current
user:

```bash
apps/vega-gtk/packaging/setup-assets.sh
```

This creates `~/.harness/mcp.json` if absent, installs
`sirius-harness-modelctl` and `sirius-harness-llama-start`, and adds the
`llama-server.service` user unit.

## Documentation

- [Installation](docs/install.md)
- [llama.cpp and systemd service setup](docs/llama-service.md)
- [Feature guide](docs/features.md)
- [Models and providers](docs/models.md)
- [Verification and routing](docs/verification-routing.md)
- [Worker pool](docs/worker-pool.md)
- [Worker agent](docs/worker-agent.md)
- [Automatic updates](docs/updates.md)
- [Plugins](docs/plugins.md)
- [Skills](docs/skills.md)
- [PhotoCraft MCP](docs/photocraft.md)
- [Troubleshooting](docs/troubleshooting.md)

## Development

Build dependencies on Fedora:

```bash
sudo dnf install gtk4-devel libadwaita-devel gtksourceview5-devel libspelling-devel
```

Ubuntu equivalents:

```bash
sudo apt-get install libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libspelling-1-dev
```

Rust and UI checks:

```bash
cargo test --workspace
cargo build -p altair
cargo build --release -p vega-gtk
pnpm install --frozen-lockfile
pnpm --filter @sirius/altair-ui build
pnpm --filter @sirius/lyra-ui build
```

## CI and release builds

| Workflow | What it builds |
| --- | --- |
| `.github/workflows/ci.yml` | Rust tests, Altair build, Altair UI and Lyra UI |
| `.github/workflows/altair-gtk.yml` | Altair Native AppImage |
| `.github/workflows/desktop.yml` | Deneb Electron AppImage |
| `.github/workflows/gtk-appimage.yml` | Vega GTK AppImage |
| `.github/workflows/flatpak.yml` | Deneb, Altair, Vega, and Lyra Flatpaks |

The Vega jobs install `libgtksourceview-5-dev` and `libspelling-1-dev` explicitly;
the Fedora equivalents are `gtksourceview5-devel` and `libspelling-devel`.

Flatpak manifests:

```text
apps/altair-gtk/flatpak.yml                              Altair Native
apps/altair/flatpak-native/org.siriusos.Deneb.Electron.yml  Deneb Electron
apps/vega-gtk/flatpak.yml                               Vega GTK
apps/lyra/flatpak-native/org.siriusos.Lyra.Electron.yml Lyra Electron
```

AppImage packaging:

```text
apps/altair-gtk/packaging/package-appimage.sh
apps/altair/desktop/scripts/package-appimage.sh
apps/vega-gtk/packaging/package-appimage.sh
```

## Repository layout

The folder names do not always match the product names:

| Directory | Product |
| --- | --- |
| `apps/altair-gtk/` | Altair Native (GTK API client) |
| `apps/altair/` | Deneb Electron shell, UI, backend, and Flatpak |
| `apps/vega-gtk/` | Vega GTK (GTK local-model client) |
| `apps/lyra/` | Lyra Electron (Electron local-model client) |
| `content/` | managed plugin and skill content |
| `crates/harness-engine/` | shared engine primitives |
| `crates/harness-server/` | optional web/API host |
| `docs/` | install and usage docs |
