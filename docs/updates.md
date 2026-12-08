# Update Features

This document covers both update paths in Sirius Harness:

1. **Content updates** — skills and plugins updated automatically when Vega or
   Lyra starts.
2. **App updates** — replacing the Vega AppImage or Lyra Electron AppImage.

They are separate mechanisms. A content update does not replace the app binary.

## Current releases

```text
Vega GTK        1.0.10
Lyra Electron   0.1.9
```

## Content updates

### What happens on startup

Vega:

```text
Vega starts
  → bootstrap bundled plugins
  → check updates.json
  → install changed skills/plugins
  → load updated MCP configuration
  → load installed plugins/skills
  → open the main window
  → if changed, show "Plugins and skills updated"
```

Lyra:

```text
Lyra starts
  → run resources/backend/altair --update
  → install changed skills/plugins
  → start the backend with updated skills/MCP
  → load the UI
  → clear disabled flags for managed items
  → show native "Plugins and skills updated" dialog
```

The ordering matters: updates happen before the backend loads the MCP
configuration and skill set.

### Manifest

Source of truth:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-updates/updates.json
```

Current shape:

```json
{
  "version": "2026-12-06.3",
  "archive": "https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-updates/content-2026-12-06.3.tar.gz",
  "sha256": "5c1ba54d00756730becee9b8912a454bde0144fdaef282f5673a507f85b6f7ea",
  "plugins": [
    "linux-ops",
    "markdown-formatter",
    "photocraft"
  ],
  "skills": [
    "journal-check",
    "markdown-formatter",
    "long-document-formatter",
    "cloudflare-fetch",
    "photocraft-design",
    "automation-health",
    "subagent-review",
    "chunked-reasoning",
    "planner-critic"
  ]
}
```

Fields:

| Field | Meaning |
| --- | --- |
| `version` | Update trigger. Must change for an update to run. |
| `archive` | HTTPS content tarball. The updater extracts `apps/` from it. |
| `sha256` | Required digest; the archive is rejected before install if it differs. |
| `plugins` | Complete managed plugin-package set. |
| `skills` | Complete managed skill set. |

The archive is limited to 40 MB. Content archives are published as immutable
release assets on `latest-updates`; the manifest itself is an overwriteable
release asset to avoid raw-GitHub caching.

### Manifest authenticity

The manifest is signed with Ed25519 before the archive hash is trusted.

Public key pinned in the app:

```text
4b20663046e42d7f22eaea034fc6eb7595b9d3b1e3e93b9852377ef0430c3350
```

The manifest contains:

```json
"signature": "…128 hex characters…"
```

Verification covers:

```text
sirius-updates-v1
version
archive
sha256
comma-separated plugins
comma-separated skills
```

The signature is checked before the archive is downloaded or installed. A
missing or invalid signature aborts the update.

Private key (not in the repository, mode 600):

```text
~/.config/sirius-update/ed25519.pem
```

The private key is the trust anchor. Losing it requires shipping a new app
build with a replacement public key.

### Managed set semantics

`plugins` and `skills` are authoritative for items managed by the updater.

| Change in repository | Result on next app start |
| --- | --- |
| Plugin added | Installed and enabled. |
| Plugin modified | Reinstalled, registry updated, enabled. |
| Plugin removed from manifest | Registry/package/backup removed; its MCP entry pruned. |
| Skill added | Installed and available. |
| Skill modified | Overwritten and removed from disabled lists. |
| Skill removed from manifest | Managed skill directory removed. |
| User-created item not listed | Left alone. |

A managed item removed from the manifest is only removed if it was recorded in
the previous managed state. This avoids deleting arbitrary user-installed
plugins or skills.

### Enabling behavior

Plugins:

- `install` sets `enabled: true`.
- Vega’s `gtk-disabled.json` entries for managed plugins are cleared.
- Lyra’s `altair-disabled-plugins` localStorage entries are cleared.

Skills:

- Vega’s `gtk-disabled.json` entries for managed skills are cleared.
- Lyra’s `altair-disabled-skills` localStorage entries are cleared.
- New skills have no disabled entry and are available immediately.

User-disabled **unmanaged** items are not changed.

### MCP ownership and pruning

When a plugin package includes an MCP bundle, its registry record stores the
owned MCP server name:

```json
{
  "name": "photocraft",
  "version": "1.0.0",
  "enabled": true,
  "tools": [],
  "mcp": ["photocraft"]
}
```

Non-MCP plugins always have the placeholder:

```json
"mcp": []
```

On removal, the updater:

1. reads MCP names from the registry;
2. falls back to the installed `plugin.json` if needed;
3. removes matching servers from:
   - `~/.harness/mcp.json`
   - `~/.config/lyra/mcp.json`
4. removes the registry entry, package, backups, and managed skills.

The registry migration that materialises `mcp` runs when installed plugins are
loaded. Existing records gain `[]` or the discovered server name.

### Files and state

```text
~/.config/sirius-harness/update-state.json
~/.config/sirius-harness/plugins/registry.json
~/.config/sirius-harness/plugins/
~/.config/sirius-harness/plugins/versions/
~/.config/sirius-harness/skills/
~/.harness/mcp.json
~/.config/lyra/mcp.json
```

`update-state.json` shape:

```json
{
  "version": "2026-12-06.2",
  "plugins": ["linux-ops", "markdown-formatter", "photocraft"],
  "skills": ["journal-check", "markdown-formatter"]
}
```

The managed arrays allow the next update to detect removals.

### Publishing a content update

1. Edit skills under:

```text
apps/vega-gtk/assets/skills/
content/skills/
```

2. Edit plugin packages under:

```text
content/plugins/
```

3. Update `updates.json`:

```json
{
  "version": "2026-12-07.1",
  "archive": "https://codeload.github.com/jonathonp3/sirius-os-harness/tar.gz/refs/heads/main",
  "plugins": ["linux-ops", "markdown-formatter", "photocraft"],
  "skills": ["journal-check", "markdown-formatter", "photocraft-design"]
}
```

4. Commit and push.

Do not reuse a version. Changing files without changing `version` does not
trigger installation.

### Failure behavior

| Condition | Result |
| --- | --- |
| Network/manifest unavailable | App opens normally; no dialog. |
| Archive download fails | App opens normally; no state write. |
| Some installs fail | Dialog reports failures; version is not marked complete. |
| Next start after failure | Update retries. |
| Version already recorded | No download, no dialog. |

A partial update does not advance `update-state.json`; the next start retries.
That can repeat a failing plugin until it is fixed.

### Manual verification

Engine updater:

```bash
cd /var/home/jonathon/sirius-os-harness
cargo run -q -p harness-engine --example update
```

Lyra backend update mode:

```bash
./target/release/altair --update
```

Inspect state:

```bash
cat ~/.config/sirius-harness/update-state.json
cat ~/.config/sirius-harness/plugins/registry.json
```

Force a recheck by removing the state file:

```bash
rm ~/.config/sirius-harness/update-state.json
```

## App updates

Gearlever is the supported AppImage update path. Every release must be
published to the consolidated GitHub `latest` release; Gearlever resolves that
endpoint, not the tag embedded in the AppImage. Do not install a local build by
copying it over a Gearlever-managed file.

See [Gearlever releases and updates](gearlever-releases.md) for the release
checklist and troubleshooting.

### Lyra Electron

Lyra has an in-app **Check for updates** action:

```text
Settings → Check for updates
```

It uses IPC `altair:update`, reads the latest `latest-lyra-electron` release,
downloads a newer AppImage, replaces the current AppImage, and relaunches.

This is not automatic. It only works for the AppImage build and only when the
release asset version differs from `app.getVersion()`.

The content updater and the app updater are independent:

```text
content updater: backend/altair --update
app updater:     Electron IPC / latest-lyra-electron AppImage
```

### Vega GTK

Vega release assets include an AppImage and `.zsync`:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-vega-gtk
```

The AppImage carries update information for `latest-vega-gtk`. AppImageUpdate or
an equivalent zsync client can update it. Vega does not currently have an
in-app AppImage self-update button.

## Trust boundary

Content updates follow the repository `main` branch and install plugin code and
skills. This is intended for the trusted house setup.

For public distribution, pin immutable release assets and verify SHA-256 or a
signature instead of following `main`.

## Flatpak behavior

Flatpak bundles are built and installed locally:

```text
VegaGtk-1.0.9.flatpak
Lyra-0.1.8.flatpak
```

The manifests grant:

```text
--share=network
--filesystem=home
--talk-name=org.freedesktop.Flatpak
```

### Content updates inside Flatpak

The same startup update runs:

```text
backend/altair --update
```

The sandbox can reach GitHub because `--share=network` is present. Skills,
plugin packages, and the update state are written under the app's Flatpak home
(`~/.var/app/<app-id>/`), so they survive Flatpak app updates but are separate
from a native/AppImage install.

Implemented and compile-tested:

- downloading `updates.json` and the repository archive;
- installing skills;
- running Lyra's `backend/altair --update` inside the Flatpak (tested);
- showing the native update dialog;
- merging plugin MCP bundles into Lyra's own config before the backend starts
  (code path tested by compilation, not yet with a live MCP bundle).

### What differs from AppImage

| Area | Flatpak behavior |
| --- | --- |
| App binary update | Only `flatpak update`; in-app AppImage self-update does nothing. |
| Vega `.zsync` | Not used. |
| Lyra “Check for updates” | Reports that Flatpak updates use `flatpak update org.siriusos.Lyra.Electron`. |
| Config location | Per-app Flatpak home; not the native `~/.config/sirius-harness` tree. |
| Host commands | Must go through `flatpak-spawn --host`; sandbox paths are not host paths. |
| MCP config | Lyra writes `mcp.json`, then converts it to `mcp-flatpak.json` with `flatpak-spawn --host` before backend startup. |

### MCP and plugin gaps

Vega converts MCP commands to `flatpak-spawn --host` at startup, so a host
binary such as `photocraft-design-mcp` can work if it exists on the host.

Lyra now sets `HARNESS_MCP_CONFIG=~/.config/lyra/mcp.json` when running the
pre-start updater, then converts that file into `mcp-flatpak.json` with
`flatpak-spawn --host` before the backend starts. A newly installed MCP bundle
therefore appears in Lyra's Flatpak MCP list on the next launch. Removed MCP
entries are pruned from the native, Lyra, and Flatpak-converted configs.

Plugins that call host tools also need care:

- a plugin script installed inside the sandbox cannot be executed by
  `flatpak-spawn --host` unless it is also visible on the host;
- the manifest's `--filesystem=home` grants file access, but it does not make
  sandbox-installed executables host-installed executables;
- `--talk-name=org.freedesktop.Flatpak` allows the escape hatch, not automatic
  path translation.

### App updates

Use Flatpak for the app:

```bash
flatpak update org.jonathonp3.Vega.Gtk
flatpak update org.siriusos.Lyra.Electron
```

Flatpak updates replace `/app`. Content updates in the app's `~/.var/app`
directory are user data and normally survive. Rebuilding the Flatpak itself is
still required for new Rust/Electron code.

### Building Flatpak bundles

`flatpak-builder` is available through the Builder Flatpak:

```bash
flatpak run --filesystem=home --command=flatpak-builder org.flatpak.Builder \
  --force-clean --install-deps-from=flathub \
  --repo=REPO --state-dir=STATE BUILD_DIR MANIFEST
```

Use the manifest directory for relative sources, or absolute source paths under
the Flatpak-visible home (`/home/<user>/...`, not `/var/home/...`).

Create installable bundles with:

```bash
flatpak build-bundle REPO VegaGtk-1.0.9.flatpak org.jonathonp3.Vega.Gtk
flatpak build-bundle REPO Lyra-0.1.8.flatpak org.siriusos.Lyra.Electron
```

The built bundles were test-installed with:

```bash
flatpak install --user --bundle VegaGtk-1.0.9.flatpak
flatpak install --user --bundle Lyra-0.1.8.flatpak
```

### Remaining Flatpak caveats

- App binaries update through `flatpak update`, not through the AppImage updater.
- Host-command plugins still need host-visible executables.
- `--filesystem=home` and `--talk-name=org.freedesktop.Flatpak` are broad
  permissions for automatically installed code and should be reviewed before
  public distribution.
- A Flatpak installed from a local bundle has no remote; auto-update requires a
  configured Flatpak remote/repository.

## Hosted Flatpak repository

A GPG-signed Flatpak repository is served from the Host:

```text
http://192.168.50.249:8768/vega
http://192.168.50.249:8768/lyra
```

Repository metadata:

```text
~/.config/sirius-flatpak-gpg
GPG fingerprint: E805F829BB8B673B9D24C8CAD2BCBD00325CF48B
Service: sirius-flatpak-repo.service (user)
```

The served files are:

```text
/var/home/jonathon/Documents/flatpak-host/vega
/var/home/jonathon/Documents/flatpak-host/lyra
```

Add a remote from a normal user session:

```bash
flatpak remote-add --user \
  --gpg-import=/var/home/jonathon/Documents/flatpak-build/sirius-flatpak.gpg \
  house-vega http://192.168.50.249:8768/vega

flatpak remote-add --user \
  --gpg-import=/var/home/jonathon/Documents/flatpak-build/sirius-flatpak.gpg \
  house-lyra http://192.168.50.249:8768/lyra
```

Then install or update:

```bash
flatpak install --user house-vega org.jonathonp3.Vega.Gtk
flatpak install --user house-lyra org.siriusos.Lyra.Electron
flatpak update --user org.jonathonp3.Vega.Gtk
flatpak update --user org.siriusos.Lyra.Electron
```

The repository summaries are signed by the GPG key. `flatpak` verifies the
summary against the imported key.

## Limitations

- Vega's content check is synchronous at startup and can delay opening by up to
  the HTTP timeout.
- Flatpak Lyra runs the pre-start `--update` helper; its app binary updates
  through `flatpak update`.
- A failed update remains pending and retries on the next start.
- Removed managed plugins are pruned; unmanaged plugins remain.
- MCP entries owned by a removed plugin are pruned from both known configs.
- The content updater does not replace the app binary.
- Lyra's native dialog appears after the window loads, not before.

## Related

- [Worker agent](worker-agent.md)
- [Worker pool](worker-pool.md)
- [Verification and routing](verification-routing.md)
- [Handoff](HANDOFF.md)
