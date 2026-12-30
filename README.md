# Sirius OS Harness

Current multi-PC setup and resume context: [Handoff](docs/HANDOFF.md).

Four harness apps built on one shared Rust engine:

| App | Best for | Runtime | Distribution |
| --- | --- | --- | --- |
| **Altair** | GNOME-first API client — DeepSeek, Kimi, and OpenAI ChatGPT | GTK4 + libadwaita | COPR RPM (Wolf-OS), AppImage |
| **Vega** | GNOME-first local client — GGUF models through llama.cpp | GTK4 + libadwaita | COPR RPM (Wolf-OS), AppImage |
| **Deneb** | Cross-desktop API client — the same providers outside GNOME | Electron shell | AppImage |
| **Lyra** | Cross-desktop local client — GGUF models through llama.cpp | Electron shell | AppImage |

The shared engine lives in `crates/harness-engine`. Apps own their UI, provider
selection, branding, and packaging.

## Before installing Vega or Lyra

Vega and Lyra need a local llama.cpp server at
`http://127.0.0.1:8080`; installing the app does not provide the model runtime.
Complete [Prerequisites and host setup](docs/prerequisites.md) first.

## Which app should I use?

- **On GNOME:** use **Altair** for API chats and **Vega** for local
  models. Both use GTK4 and libadwaita, native header bars, and GNOME file
  pickers.
- **Outside GNOME, or on Windows/macOS:** use **Deneb**. It runs the
  same engine and providers but is intentionally desktop-agnostic rather than
  trying to imitate a native GNOME app.
- **Outside GNOME with local models:** use **Lyra**. It keeps Deneb's
  interface but enables the local llama.cpp provider and hides remote providers
  by default.

## One app family

The four apps share the same crescent-orbit icon geometry. Each has its own
palette so it stays recognizable in a dock, launcher, or window list.

| App | Icon | Palette |
| --- | --- | --- |
| **Altair** | <img src="docs/images/altair-icon.png" width="96" alt="Altair icon"> | Teal / coral / blue-violet |
| **Vega** | <img src="docs/images/vega-icon.png" width="96" alt="Vega icon"> | Blue / gold / green |
| **Deneb** | <img src="docs/images/deneb-icon.png" width="96" alt="Deneb icon"> | Violet / cyan / pink-peach |
| **Lyra** | <img src="docs/images/lyra-icon.png" width="96" alt="Lyra icon"> | Plum / pink / amber / aqua |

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
| **Altair** | [latest](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest) |
| **Deneb** | [latest](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest) |
| **Vega** | [latest](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest) |
| **Lyra** | [latest](https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest) |

Each product's current version is the filename in the `latest` release.
The legacy `latest-<product>` tags are no longer published to. Use `latest`.

Per-artifact checksums are published alongside each asset in the `latest`
release. Do not rely on checksums copied into this file; they go stale.

Full provider-manager, keychain, ordering, discovery, and packaging notes:
[Provider manager and current app state](docs/provider-manager.md).

## Vega

| Light | Golden Sand | Dark |
| --- | --- | --- |
| ![Vega light](docs/images/vega-light.png) | ![Vega Golden Sand](docs/images/vega-golden-sand.png) | ![Vega dark](docs/images/vega-dark.png) |

Vega keeps the chat surface first: reasoning, Markdown, per-message actions,
optional tool cards, and a single four-card tool history. It also carries the
local model manager, prompt library, session comparison and sync, document
retrieval, and opt-in remote providers, with secondary workspace windows in
closeable header bars and infrequent actions grouped into compact menus. When
the agent starts looping, a banner opens a diagnostics panel with the loop type,
current settings, and suggested next steps. Long local chats can promote to a
temporary 49,152-token CPU-KV window without starting a new chat; the profile
resets when the chat changes or Vega closes.

## Lyra

![Lyra](docs/images/lyra-electron.png)

Lyra brings Vega's local-model workflow to the Deneb
interface. Local llama.cpp is the default provider; remote providers are hidden
unless enabled in **Settings → Remote providers**.

- **Models:** select an installed GGUF with **Use model**; llama-server
  restarts and Lyra reloads. **Details** shows shards, the projector, and the
  extra PLE shard.
- **Hugging Face:** search GGUF repositories, inspect files, install, and watch
  download progress.
- **Local-first:** `http://127.0.0.1:8080` is the default; remote providers are
  hidden until enabled in Settings.
- **Copy chat:** copy the full transcript from the composer or command palette.
- **Feedback and branch:** rate responses and branch from an assistant message.
- **Compare chats:** select two chats and compare their transcripts side by side.
- **Compare models:** run the same prompt on two local models side by side.
- **Sync:** share a folder and owner name with Vega to sync chats and import
  shared sessions, or use an authenticated hosted sync server.
- **Work details:** Compact, Standard, Detailed, and Verbose, with collapse on
  completion or the next message.
- **Web research:** opt-in search, page fetch, and downloads that follow the
  shared permission-prompt setting.
- **Docs:** index explicitly added files, folders, and opt-in code folders
  locally, with progress and optional document retrieval per chat.
- **Library:** built-in and saved prompt templates plus named workflow presets.
- **Help:** diagnostics, model-server probe, update checks, and troubleshooting.
- **Performance:** benchmark history, tune results, and on-demand benchmark run.
- **Loop diagnostics:** the same clickable **Diagnose** banner and
  **Loop diagnostics** window as Vega, also available from the command palette.
- **Long local chats:** temporary 49,152-token CPU-KV promotion before
  compaction, reset on chat/model changes, backend restart, or app exit.

**Why local first:** Lyra is the Electron equivalent of Vega. Local llama.cpp
and hidden remote providers are the default, so a local-model user gets a
focused offline workspace without accidental cloud configuration. Remote
providers can be enabled explicitly when wanted.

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

All four apps share a default-on **Disable permission prompts** setting under
**Settings**. With it on, tool calls and web downloads run without approval
dialogs; turning it off restores them. The current permission mode's tool and
sandbox limits still apply.

## Custom providers and API keys

Altair and Deneb both expose a provider manager:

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

## Install

Altair and Vega are available as COPR RPMs for Wolf-OS; Deneb and Lyra remain
AppImage-first. All four products also publish AppImages; see
[AppImage downloads](#appimage-downloads). Vega and Lyra need the
`llama-server` prerequisites from
[Prerequisites and host setup](docs/prerequisites.md) before the first chat.

### RPM via COPR (Wolf-OS)

Altair and Vega are packaged as separate RPMs from this repository:

```text
sirius-os-altair
sirius-os-vega
```

Enable the COPR repository and install them:

```bash
sudo curl -Lo /etc/yum.repos.d/_copr_jonathonp3-sirius-os.repo \
  "https://copr.fedorainfracloud.org/coprs/jonathonp3/sirius-os/repo/fedora-$(rpm -E %fedora)/jonathonp3-sirius-os-fedora-$(rpm -E %fedora).repo"
sudo rpm-ostree install sirius-os-altair sirius-os-vega
sudo systemctl reboot
```

Release tags are app-specific: `altair-v<version>` and `vega-v<version>`.
The tag workflows build each SRPM with vendored Cargo dependencies, submit it
to COPR, and attach the SRPM to a draft GitHub release.

After installing `sirius-os-vega`, run the helper/asset setup for your user:

```bash
/usr/share/vega/setup-assets.sh
```

---

## Features

### Altair

- Native GTK4 and libadwaita API client for DeepSeek, Kimi, and OpenAI ChatGPT.
- GNOME-style icon-only header, composer and sidebar actions with native settings and About windows.
- Profiles, workspaces, searchable sessions, attachments, and exports.
- Streaming Markdown, inline tool cards, approvals, and MCP panels.
- Automatic Sweet and Space-dark libadwaita color overlays when Altair uses
  the System theme, matched to GNOME’s GTK theme and light/dark mode.
  Per-user overrides can be placed at
  `~/.local/share/themes/<gtk-theme>/libadwaita/{light,dark}.css`.
- AppImage builds.

### Deneb

- Electron shell over the bundled Harness backend and API providers.
- DeepSeek, Kimi, and OpenAI ChatGPT profiles, sessions, workspaces, and attachments.
- Markdown chat, tool cards, approvals, MCP panels, and exports.
- Plan mode for read-only planning, with subagent delegation disabled.
- AppImage builds, kept separate from the native GTK clients.

### Vega

- Native GTK4 and libadwaita app; no local web server required.
- GNOME-style icon-only header, composer and sidebar actions with modern workspace-tab styling.
- Local llama.cpp GGUF models, active-model highlighting, and model restart.
- Model cards with alias, size, quantization, and vision metadata, plus a
  dedicated shard/projector details view.
- Hugging Face GGUF search, file selection, download progress, and cancel.
- Local runtime status, Start/Stop/Restart controls, and setup validation for
  the llama.cpp service.
- Performance dashboard with benchmark history, tune results, and a run action.
- Local-first remote providers: opt-in built-in or custom OpenAI-compatible
  provider with keychain-backed API keys, a full custom provider manager, model
  discovery, ordering, managed-profile selection, a connection test, and an
  optional stop-local-runtime policy while remote mode is active.
- Text and image attachments, plus a workspace image browser with previews.
- Prompt-template library and reusable workflow presets.
- Sessions sidebar with full-message search and snippets, pin, rename, delete, and
  Markdown/JSON/HTML/text export, including bulk export.
- Lyra-style workspace tabs with persisted open tabs, close controls, and the
  workspace picker for adding or switching workspaces.
- Side-by-side comparison of two selected chats.
- Side-by-side local model comparison with automatic original-model restore.
- Shared/cloud session sync through a chosen folder, with owner namespaces and
  shared-session import, plus optional authenticated hosted sync.
- Searchable command palette with Ctrl+K.
- File editor with unified/split diffs and per-hunk Accept/Reject.
- Agent teamwork toggle and a live subagent status/terminate panel.
- Opt-in web research with web search, page fetch, and downloads that follow
  the shared permission-prompt setting.
- Documents manager for local, opt-in document/code retrieval with progress.
- Reasoning effort and named session-permission controls, with Full Access
  confirmation.
- Streaming Markdown with headings, lists, links, inline code, and fenced code
  blocks styled with the Golden Sand palette.
- Temporary “Thinking…” block that is removed when the final answer arrives.
- Stop button that aborts the active agent task immediately.
- Approval dialogs when permission prompts are enabled: **Deny**, **Until
  done**, and **Approve**.
- MCP server and tool browser, including reload, failure reporting, and
  per-server Verify.
- Skills and plugins toggles that persist across launches.
- Spell checking with libspelling.
- Themes: System, Light, Dark, Sepia, Golden Sand, Xterm, Dracula, Nord,
  Catppuccin Frappe, Everblush, Horizon, IR Black, plus custom GTK XML themes.
- Automatic Sweet and Space-dark libadwaita color overlays when Vega uses
  the System theme, matched to GNOME’s GTK theme and light/dark mode.
  Per-user overrides can be placed at
  `~/.local/share/themes/<gtk-theme>/libadwaita/{light,dark}.css`.
- Font, text-size, screen-size, Help, diagnostics, and copyable settings.
- AppImage builds.

### Lyra

- Electron shell using the Deneb interface for local llama.cpp models.
- **Local models:** immediate **Use model** switching, Hugging Face search,
  install, download progress/cancel, model cards, and **Details** for shards,
  projector, and extra PLE shard.
- **Local runtime:** service health, Start/Stop/Restart/Refresh, setup check,
  and last tune results.
- **Performance and comparison:** benchmark/tune dashboard and same-prompt
  side-by-side local model comparison with automatic original-model restore.
- **Chat:** Markdown, reasoning, optional tool cards, work-detail/collapse
  settings, loop diagnostics, text/image attachments, stop, undo, approvals,
  feedback, branch from response, copy chat, spell check, and an emoji picker.
- **Sessions and workspaces:** workspace tabs, full-message search with
  snippets, pin/rename/delete, bulk export/delete, Markdown/JSON/HTML/text
  export, session comparison, shared-folder or hosted sync, and the
  prompt/workflow library.
- **Workspace and tools:** file browser/editor with unified/split diff and
  per-hunk accept/reject, image browser, command palette, MCP verify, memory,
  scheduled tasks, tool calls, subagent status/terminate, skills/plugins, and
  tunables.
- **Agent controls:** effort, agent teamwork, orchestrator mode, plan mode,
  edit permissions, per-repository Git allowlist, opt-in web research with
  downloads that follow the shared permission-prompt setting, and local
  document retrieval.
- **Remote providers:** opt-in with provider manager, custom
  OpenAI-compatible providers, keychain keys, and the secrets file path;
  connection testing, and an optional stop-local-runtime policy while remote
  mode is active. Local llama.cpp remains the default.
- Help and diagnostics panel, custom CSS themes, screen-size control, and
  AppImage builds.
- AppImage builds.

---

## AppImage downloads

Every AppImage is published to one consolidated release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

It carries the current build of each product:

```text
Altair-<version>.AppImage
Deneb-<version>.AppImage
Vega-<version>.AppImage
Lyra-<version>.AppImage
```

Gearlever update source, identical for every product:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest
File:        <Product>-*.AppImage
```

All AppImages embed GitHub zsync update information and publish matching
`.zsync` assets, so Gearlever and AppImageUpdate can update them in place.
They do not self-update without one of those external tools.

Altair and Vega are built in GitHub Actions inside a Fedora 45 container using
Fedora's GTK4, libadwaita, GtkSourceView 5, libspelling, and ICU development
packages. Their installed AppImages use the host Fedora libraries and no
longer bundle duplicate libspelling and ICU copies. Deneb and Lyra are also
built in Fedora 45 containers; their Electron/Chromium runtime remains bundled
by Electron.

The app IDs and release asset prefixes use the same short product names. If an
older install still uses a previous app ID or asset prefix, remove it and
install the new AppImage fresh.

---

## Requirements

- **Altair:** a DeepSeek, Kimi, or OpenAI API key.
- **Deneb:** a DeepSeek, Kimi, or OpenAI API key. The Harness backend is bundled.
- **Vega:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.
- **Lyra:** a configured `llama-server` on `127.0.0.1:8080` with
  GGUF models under `~/.local/share/llama.cpp/models`.

Model switching in Vega uses
`~/.local/bin/sirius-harness-modelctl`, which restarts the user
`llama-server` service and waits for `/health`.

---

## Vega helper setup

Install the model helpers, MCP examples, plugins, and skills for the current
user:

```bash
# RPM install
/usr/share/vega/setup-assets.sh

# Source checkout or extracted AppImage
apps/vega/packaging/setup-assets.sh
```

This creates `~/.harness/mcp.json` if absent, installs
`sirius-harness-modelctl`, `sirius-harness-llama-start` and
`sirius-harness-health`, and adds the `llama-server.service` user unit. See
[llama.cpp and systemd service setup](docs/llama-service.md#health-check) for
the health snapshot and its `--bench` mode.

## Documentation

- [Installation](docs/install.md)
- [Install from scratch and update](docs/setup-from-scratch.md)
- [llama.cpp and systemd service setup](docs/llama-service.md)
- [Feature guide](docs/features.md)
- [Models and providers](docs/models.md)
- [Performance and model comparison](docs/performance.md)
- [Session sync and sharing](docs/session-sync.md)
- [Headless runs](docs/headless.md)
- [Optional remote providers](docs/remote-providers.md)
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
cargo build -p harness-desktop
cargo build -p altair
cargo build --release -p vega
pnpm install --frozen-lockfile
pnpm --filter @sirius/deneb-ui build
pnpm --filter @sirius/lyra-ui build
```

The Rust crate in `apps/deneb/` is the shared desktop backend
(`harness-desktop`). Both Electron packages and the standalone host service use
the `harness-desktop` binary. For a one-shot run without a GUI, use
`harness-desktop headless "<task>"`; add `--json` for NDJSON events. See
[Headless runs](docs/headless.md).

## CI and release builds

| Workflow | What it builds |
| --- | --- |
| `.github/workflows/ci.yml` | Rust tests, desktop backend, Altair and Vega builds, UI builds |
| `.github/workflows/altair.yml` | Altair AppImage |
| `.github/workflows/altair-copr.yml` | Altair COPR SRPM |
| `.github/workflows/deneb.yml` | Deneb AppImage |
| `.github/workflows/lyra.yml` | Lyra AppImage |
| `.github/workflows/vega.yml` | Vega AppImage |
| `.github/workflows/vega-copr.yml` | Vega COPR SRPM |

The Vega jobs install `libgtksourceview-5-dev` and `libspelling-1-dev` explicitly;
the Fedora equivalents are `gtksourceview5-devel` and `libspelling-devel`.

AppImage packaging:

```text
apps/altair/packaging/package-appimage.sh
apps/deneb/desktop/scripts/package-appimage.sh
apps/vega/packaging/package-appimage.sh
```

RPM packaging:

```text
rpm/sirius-os-altair.spec
rpm/sirius-os-vega.spec
scripts/build-srpm-altair.sh
scripts/build-srpm-vega.sh
```

## Repository layout

| Directory | Product |
| --- | --- |
| `apps/altair/` | Altair (GTK API client) |
| `apps/deneb/` | Deneb (Electron API client, UI, shared desktop backend, and AppImage packaging) |
| `apps/lyra/` | Lyra (Electron local-model client) |
| `apps/vega/` | Vega (GTK local-model client) |
| `content/` | managed plugin and skill content |
| `crates/harness-engine/` | shared engine primitives |
| `crates/harness-gtk/` | shared GTK app shell, chat renderer, themes, dialogs, and UI helpers |
| `crates/harness-server/` | optional web/API host |
| `docs/` | install and usage docs |
