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
apps/altair/flatpak/org.siriusos.Altair.yml
apps/local-harness/flatpak/org.jonathonp3.LocalHarness.yml
```

GitHub Actions builds both with the GNOME 51 SDK and uploads Flatpak artifacts.
