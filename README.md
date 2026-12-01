# Sirius OS Harness

One Rust engine, multiple harness applications.

```text
crates/harness-engine/   shared engine primitives
apps/local-harness/      local llama.cpp app + local UI
apps/altair/             DeepSeek/Kimi app + DSH-like UI
ui/                      per-app and shared frontend workspaces
```

## Boundary

- `harness-engine` must stay UI- and app-agnostic.
- Apps own provider selection, branding, packaging, and UI.
- Shared fixes belong in the engine; app-specific behavior stays in the app.
- Do not copy engine source into an app.

## Current extraction

The first engine modules are:

```text
approval
calc
llm
providers
registry
```

The app keeps thin re-export shims so existing `crate::module` paths continue to work while further modules are extracted.

## Build

```bash
cargo check
cargo test
```

## Flatpak

```text
apps/altair/flatpak-native/org.siriusos.Altair.Native.yml
apps/local-harness/flatpak/org.jonathonp3.LocalHarness.yml
```

GitHub Actions builds Local Harness with the GNOME 51 SDK and Altair Native with Electron2.BaseApp.

## Altair native AppImage

Download the latest AppImage from
`https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-desktop`.

Gear Lever update configuration:

```text
Update source: GitHub Releases
Repository:    jonathonp3/sirius-os-harness
Release tag:   latest-desktop
File name:     Altair-*.AppImage
```

Full wildcard update URL:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/download/*/Altair-*.AppImage
```

The AppImage bundles the Altair backend, UI and models. Use
**Settings → Check for updates** for the built-in one-click updater.

### DeepSeek 401

`401 Authentication Fails` means the DeepSeek API key was rejected. Verify the
key against `https://api.deepseek.com/models`, then update
`~/.config/local-harness/secrets.env` and restart Altair. The native app ignores
inherited `DEEPSEEK_API_KEY`/`MOONSHOT_API_KEY` values so the secrets file wins.

### Altair secrets

Altair keeps its own credentials at:

```text
~/.config/altair/secrets.env
```

Local Harness keeps its own at:

```text
~/.config/local-harness/secrets.env
```

Keep both at mode `600`. The Altair AppImage creates the Altair file if it
does not exist.

## Altair Native Flatpak

The native Electron build is published in addition to the AppImage:

```bash
flatpak remote-add --if-not-exists altair-native \
  https://jonathonp3.github.io/sirius-os-harness/altair-native/altair-native.flatpakrepo
flatpak install altair-native org.siriusos.Altair.Native
```

It uses `org.electronjs.Electron2.BaseApp`, bundles the Rust backend/UI/models,
and has home filesystem and host-bridge permissions.
