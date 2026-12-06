# Automatic updates

Vega 1.0.5 checks for skill and plugin updates when it starts.

## Flow

```text
read updates.json from main
compare version with ~/.config/local-harness/update-state.json
download the repository archive if the version changed
install skills from apps/vega-gtk/assets/skills
install skills from apps/local-harness/skills
install plugin packages from apps/local-harness/plugins
show "Plugins and skills updated"
```

The dialog lists the updated plugin and skill names. If the version has not
changed, no download or dialog occurs.

## Manifest

The manifest is:

```text
https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/updates.json
```

Current format:

```json
{
  "version": "2026-12-06.2",
  "archive": "https://codeload.github.com/jonathonp3/sirius-os-harness/tar.gz/refs/heads/main",
  "plugins": ["linux-ops", "markdown-formatter", "photocraft"],
  "skills": ["journal-check", "markdown-formatter", "photocraft-design"]
}
```

Bump `version` whenever skills, plugins, or their packaged commands change.
The version is the update trigger; file contents alone do not trigger a check.

`plugins` and `skills` are the managed set:

- newly added and modified items are installed and enabled;
- managed items are removed from Vega/Lyra disabled lists;
- managed items no longer listed in the manifest are removed from the managed
  install on the next update, including their MCP server entry in
  `~/.harness/mcp.json` and `~/.config/lyra/mcp.json`.

Keep both arrays complete when editing the manifest.

## Paths

```text
~/.config/local-harness/skills
~/.config/local-harness/plugins
~/.config/local-harness/update-state.json
```

Existing user-created plugin packages are not deleted. Packages present in the
repository are updated through the normal plugin install/backup path.

## Failure behavior

- Network or manifest failure: Vega starts normally; no update dialog.
- Partial install: the dialog reports the failure; the update version is not
  marked complete, so it retries on the next start.
- The archive is limited to 40 MB and uses HTTPS.

## Trust boundary

This updater installs code and skills from the repository's `main` branch. It is
appropriate for this trusted house setup. A public release should pin release
assets and verify a SHA-256 or signature instead of following `main`.

## Lyra

Lyra Electron 0.1.4 runs the same updater before starting its backend:

```text
resources/backend/altair --update
```

The backend returns the same report, and Electron shows the native
`Plugins and skills updated` dialog after the window loads. This ordering means
updated skills and MCP configuration are loaded by the backend that serves the
session.
