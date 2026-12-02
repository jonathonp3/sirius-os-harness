# Features

## Altair Native

Altair is the API-backed harness for DeepSeek and Kimi.

### Chat and sessions

- Workspaces and searchable session history.
- Pin, rename, and delete sessions.
- Bulk session selection and export.
- Export as Markdown, JSON, HTML, or text.
- Streaming Markdown with code blocks and copy actions.
- Reasoning/tool activity separated from the final answer.
- “Until done” approval option for repeated tool approvals.

### Providers and tools

- DeepSeek and Kimi providers with model discovery and selection.
- Provider/model switching from the desktop UI.
- MCP connections and tool cards.
- File and image attachments.
- Built-in update check.
- Native AppImage and Flatpak releases.

## Local Harness GTK

Local Harness GTK is the native desktop app for local llama.cpp models.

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
- Restart the active model through `local-harness-modelctl`.
- Hugging Face GGUF repository search.
- File picker with size, download progress, and cancel.
- Downloads are not loaded automatically; select the model card afterward.

### Tools and settings

- MCP server, tool, and failure browser with reload.
- Skills and plugins switches, persisted in
  `~/.config/local-harness/gtk-disabled.json`.
- Themes: System, Light, Dark, Sepia, Solarized Dark, Solarized Light
  (Golden Sand).
- Font family, text size, and window size.
- Help, diagnostics, version information, and copy buttons.

## Shared engine

Both apps use `crates/harness-engine` for:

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
