# Provider manager and current app state

Last updated: 2026-12-07

This file records the state of the Altair Native and Deneb Electron provider
manager so a new chat can resume without rediscovering the implementation.

## Current release artifacts

| App | Version | Asset | SHA-256 |
| --- | --- | --- | --- |
| Altair Native | 0.3.0 | `AltairNative-0.3.0.AppImage` | `b3667bcf3744445650d63a7d42119b79a38e8d82a153083436f23e55b7352b81` |
| Altair Native | 0.3.0 | `AltairNative-0.3.0.flatpak` | `53a3e7e656a7be0a15e49c2428547022666ccd06bf56e3df41714c2192fa86eb` |
| Deneb Electron | 0.3.0 | `Deneb-0.3.0.AppImage` | `41589b8dcd2286a6ceca7ad520f146556ef1750e3cc26ad3322cc827b13d1a8f` |
| Deneb Electron | 0.3.0 | `Deneb-0.3.0.flatpak` | `b2cd896c5ed2e5ad29751549dc4d7f49748bc85565ea99177568374d6bde19db` |

Download channels:

- <https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-native>
- <https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-deneb-electron>

Both release tags contain only the 0.3.0 artifacts. The repository-wide
"Latest" badge still points at Lyra; use the app-specific tags above.

## Provider manager

Both apps support custom OpenAI-compatible providers.

### Altair Native

Open the manager from the header:

```text
Providers
```

or from:

```text
Settings -> Model providers -> Custom providers -> Manage
```

The edit form supports:

```text
Provider ID
Display name
Base URL
API protocol (read-only: OpenAI Chat Completions)
API key
Models
Fetch available models
Discovered model checkboxes and search
Move model up/down
Delete provider
```

Provider order uses the up/down buttons in the manager. Model order uses
**Move model up/down**.

### Deneb Electron

```text
Settings -> Model providers
```

The **Active model** section is read-only status. Model editing happens under
**Model providers**.

Deneb supports:

- add/edit/delete provider
- drag provider ordering
- drag model ordering in the edit form
- Fetch available models
- checkbox discovery with search
- Select visible / Clear selection
- Save includes checked discovered models
- OpenRouter gateway preset

## Keys

API keys are stored in the Secret Service keychain, keyed by provider ID:

```text
service:  sirius-harness-provider
provider: <provider-id>
```

Keys are not written into `models.json`.

- A blank key field while editing preserves the saved key.
- Pasting `export OPENROUTER_API_KEY=sk-or-...` is normalized to the raw key.
- A new provider with the same base URL and a blank key reuses the key from an
  existing provider with that endpoint.
- Removing a provider clears its keychain entry.

### OpenRouter key names

OpenRouter has two key names, and they are used by different provider rows:

| Path | Key name | Used by |
| --- | --- | --- |
| Built-in OpenRouter profiles | `OPENROUTER_API_KEY` | `openrouter-auto`, `openrouter-free`, `openrouter-gpt-4o-mini` |
| Custom provider `openrouter` | `CUSTOM_OPENROUTER_KEY` | Models added through the provider manager |

The built-in profiles and the custom provider are independent. A built-in
OpenRouter chat can work while the custom provider still reports **key
missing**. That means the chat profile found `OPENROUTER_API_KEY`, but the
custom provider has no keychain entry and no `CUSTOM_OPENROUTER_KEY`.

To make both ready, store both names with the same key in the app's secrets
file:

```text
~/.config/altair/secrets.env    # Altair Native
~/.config/deneb/secrets.env     # Deneb Electron
```

```bash
OPENROUTER_API_KEY=sk-or-v1-...
CUSTOM_OPENROUTER_KEY=sk-or-v1-...
chmod 600 ~/.config/deneb/secrets.env
```

Deneb passes its own secrets file explicitly (`HARNESS_SECRETS`), so it does
not need Altair installed. Never commit keys to the repository or place them in
`models.json`.

The provider **OpenRouter** status row checks `OPENROUTER_API_KEY`; the custom
provider manager checks `CUSTOM_OPENROUTER_KEY` or the Secret Service keychain.
That is why the two status labels can differ.

## Model discovery

**Fetch available models** calls:

```text
GET {base URL}/models
Authorization: Bearer {key}
```

If the key field is blank, the saved keychain key is used.

Discovery behavior:

- checks only models already in the provider
- manually checked models remain checked while searching
- search is token-based, so `nemo free` matches
  `nvidia/nemotron-3.5-lightning:free`
- **Save provider** includes checked discovered models
- unchecked discovered models are removed on save
- **Apply selected models** is optional
- **Select visible** deliberately selects all filtered results

## Ordering and persistence

Altair:

```text
~/.config/altair/models.json
~/.config/altair/provider-order.json
~/.config/altair/provider-audit.log
~/.config/altair/models.json.bak-<timestamp>
```

Deneb:

```text
~/.config/deneb/models.json
```

Deneb previously pointed its backend at `resources/models.json` inside the
read-only AppImage mount, which caused:

```text
Error: Read-only file system (os error 30)
```

The backend now uses `~/.config/deneb/models.json`, seeded once from the bundled
models.

Every provider save/remove creates a registry backup and writes an audit entry
with the action, provider, removed profile count, and backup path. Removing a
provider also repairs `default` if it pointed at a removed profile.

## OpenRouter setup

Use the base URL, not the full chat endpoint:

```text
Base URL: https://openrouter.ai/api/v1
```

Example model:

```text
nvidia/nemotron-3.5-lightning:free | Nemotron 3.5 | 131072 | 8192
```

The OpenRouter credential is an `sk-or-v1-...` key. The `:free` model has no
per-token charge but is subject to rate limits and hidden reasoning tokens.

`openrouter/auto` is the gateway route. It is not client-side automatic
fallback.

## Flatpak installation

### Electron base for Deneb

Install this before the Deneb Flatpak:

```bash
flatpak install flathub org.electronjs.Electron2.BaseApp/x86_64/25.08
```

If Flathub is not configured:

```bash
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install flathub org.electronjs.Electron2.BaseApp/x86_64/25.08
```

Then:

```bash
flatpak install --user ~/Downloads/Deneb-0.3.0.flatpak
```

### Altair

```bash
flatpak install --user ~/Downloads/AltairNative-0.3.0.flatpak
```

The Deneb Flatpak bundle is published, but it was not install-tested in this
environment because the Electron base could not be installed inside the
sandbox. Install the base on the normal desktop session first.

## Current limitations

- Native API protocol support is **OpenAI Chat Completions only**.
- Anthropic Messages, OpenAI Responses, and Gemini native APIs require adapters
  or an OpenAI-compatible gateway.
- Automatic model fallback is not implemented in the client. Use
  `openrouter/auto` or another gateway for routing/fallback.
- Altair uses up/down ordering; Deneb uses true drag ordering.
- Long chats cost more because each request resends the conversation context.
  Start a new chat for a new task, or compact/truncate long conversations.
- Free OpenRouter models can be rate-limited or unavailable.

## Packaging notes

AppImages:

```bash
# Rust apps
CARGO_HOME=$PWD/.cargo-home cargo build --release -p altair -p altair-gtk

# Deneb renderer
cd apps/altair/desktop
node node_modules/typescript/bin/tsc -p tsconfig.json
./node_modules/.bin/electron-builder --linux AppImage
bash scripts/package-appimage.sh

# Altair GTK
cd apps/altair-gtk
VERSION=0.3.0 BIN=../../target/release/altair-gtk bash packaging/package-appimage.sh
```

Flatpak manifests:

```text
apps/altair-gtk/flatpak.yml
apps/altair/flatpak-native/org.siriusos.Deneb.Electron.yml
```

The normal Flatpak build needs `flatpak-builder` and working user namespaces.
A nested DSH sandbox may reject the build sandbox with:

```text
Unable to allocate instance id
```

In that case, assemble bundles with `flatpak build-init`, `flatpak build-finish`,
`flatpak build-export`, and `flatpak build-bundle`, or build from a normal host
session.
