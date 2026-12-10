# Features

## Deneb Electron

Deneb Electron is the API-backed harness for DeepSeek and Kimi.

### Chat and sessions

- Workspaces and searchable session history.
- Long chats resume without re-sending history the agent already compacted.
- Pin, rename, and delete sessions.
- Bulk session selection and export.
- Export as Markdown, JSON, HTML, or text.
- Streaming Markdown with code blocks and copy actions.
- Reasoning/tool activity separated from the final answer.
- “Until done” approval option for repeated tool approvals.

### Providers and tools

- DeepSeek and Kimi providers with model discovery and selection.
- Provider/model switching from the desktop UI.
- MCP connections and tool cards, with per-server state and Verify.
- File and image attachments.
- Built-in update check.
- Native AppImage and Flatpak releases.

## Vega GTK

Vega GTK is the native desktop app for local llama.cpp models.

### Chat

- Native GTK4/libadwaita interface with no local web server.
- Sessions sidebar with search, pin, rename, delete, and bulk selection.
- Right-click chat export as Markdown or plain text.
- Markdown rendering with headings, lists, links, inline code, and fenced code
  blocks using the Golden Sand palette.
- Temporary reasoning block shown while working, removed when the answer is
  complete.
- Stop aborts the running agent immediately.
- Approvals: **Deny**, **Until done**, and **Approve**. Until done is the Enter
  default and lasts for the current run.
- libspelling spell check with suggestions.

### Models

- Installed GGUF cards with active-model highlighting.
- Restart the active model through `sirius-harness-modelctl`.
- Hugging Face GGUF repository search.
- File picker with size, download progress, and cancel.
- Downloads are not loaded automatically; select the model card afterward.

### Tools and settings

- MCP server, tool, and failure browser with per-server **Verify**.
- Each server shows `running` or `idle`. `idle` is healthy: servers start on the
  first tool call, so nothing spawns at startup.
- Skills and plugins switches, persisted in
  `~/.config/sirius-harness/gtk-disabled.json`.
- Themes: System, Light, Dark, Sepia, Solarized Dark, Solarized Light
  (Golden Sand).
- Font family, text size, and window size.
- Help, diagnostics, version information, and copy buttons.

## Lyra Electron

Lyra Electron is the local-model edition of Deneb Electron.

- Same Deneb chat, workspace, tool, and export interface.
- Local llama.cpp provider only; remote providers are hidden.
- Model settings list installed GGUFs and open an 8-second confirmation.
- **Save and restart** switches llama-server and restarts Lyra.
- Hugging Face GGUF search, file listing, install, and download progress.
- No API-key, secrets, or billing settings.
- Vega-family crescent icon with a plum, amber, ivory, and aqua palette.

## Shared engine

All four apps use `crates/harness-engine` for:

```text
approval
LLM streaming
tool execution
MCP
sessions
workspaces
skills
plugins
```

App-specific UI, provider selection, packaging, and defaults stay in each app.
