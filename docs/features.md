# Features

## Tool loading

All apps share the harness engine and use the `lean` tool profile by default.
A run starts with the core coding tools (`read_file`, `write_file`,
`edit_file`, `patch`, `glob`, `bash`) and a `tool_search` tool. Optional MCP,
plugin, skill, memory, web, document, and validation tools are not sent in the
request until the model enables them with `tool_search`.

In Vega and Lyra, **Settings → Agent → Tool profile** exposes this choice. Lean
is the default; Full is an explicit opt-in. Session permission is separate: a
Full Access permission controls what the agent may do, not how many tools are
sent.

Lean mode also uses a compact coding prompt: the skills list, MCP summary, and
feature-specific prose are not included by default. `tool_search` can still
find skills; a matching skill enables the `skill` tool. The `full` profile
restores the complete catalog and the full prompt.

For the CLI, Altair, and Deneb, use a profile with
`"tool_profile": "full"` or set `HARNESS_TOOL_PROFILE=full` to restore the
complete catalog every turn. In Vega and Lyra, the Settings selector is
authoritative.

## Permission prompts

All four apps share one **Settings → Disable permission prompts** switch. It is
on by default: approval prompts for tool calls, shell commands, and web
downloads are bypassed, so the run continues without an approval dialog. The
current permission mode's tool and sandbox limits still apply. Turn the switch
off to restore the approval dialogs. The warning in Settings notes that Stop
can interrupt a run but completed actions cannot be undone. Full Access
selection is unchanged.

## Deneb

Deneb is the API-backed harness for DeepSeek and Kimi.

### Chat and sessions

- Workspaces and searchable session history.
- Long chats resume without re-sending history the agent already compacted.
- Pin, rename, and delete sessions.
- Bulk session selection and export.
- Export as Markdown, JSON, HTML, or text.
- Streaming Markdown with code blocks and copy actions.
- Reasoning/tool activity separated from the final answer.
- Tools start collapsed in the current reply; open a tool step to inspect its
  inputs and output.
- “Until done” approval option for repeated tool approvals when permission
  prompts are enabled.
- Plan mode: read-only planning that disables subagent delegation.
- Per-repository Git `add`/`commit`/`push` permissions from **Settings → Git
  permissions**.

### Providers and tools

- DeepSeek and Kimi providers with model discovery and selection.
- Provider/model switching from the desktop UI.
- MCP connections and tool cards, with per-server state and Verify.
- File and image attachments.
- Built-in update check.
- Native AppImage releases.

## Vega

Vega is the native desktop app for local llama.cpp models.

### Chat

- Native GTK4/libadwaita interface with no local web server.
- Sessions sidebar with search, pin, rename, delete, and bulk selection.
- Workspace tabs with persisted open tabs and close controls alongside the
  workspace picker.
- Sidebar search matches chat titles and message content, showing a message
  snippet for content matches.
- Text and image attachments for the next message, plus a workspace image
  browser with previews. Image attachments require a vision-capable local
  model.
- Searchable command palette (Ctrl+K) for chats, panels, settings, and files.
- Workspace file editor with unified and split diffs, per-hunk Accept/Reject,
  and save support.
- Agent teamwork toggle for subagent delegation in normal chats, with a live
  Subagents sidebar showing child state and a Terminate control. Orchestrator
  mode always enables delegation.
- Right-click chat export as Markdown, JSON, HTML, or plain text. Bulk-export
  selected chats through the sidebar.
- Compare exactly two selected chats side by side from **Tools → Compare
  selected chats**.
- Side-by-side local model comparison with the same prompt and automatic
  restoration of the original selection.
- Shared/cloud session sync through a chosen folder, with owner namespaces and
  shared-session import; optional hosted sync with authenticated accounts.
- Prompt-template library with built-in templates, saved user prompts, and
  reusable workflow presets for the prompt plus agent settings. Presets never
  store or grant Full Access.
- Markdown rendering with headings, lists, links, inline code, and fenced code
  blocks using the Golden Sand palette.
- Reasoning block remains available after working, with a one-line summary when
  collapsed and the full trace on expand.
- Tool calls are hidden by default; enable **Show tool calls** in Settings to
  display collapsed tool steps and inspect their arguments or output.
- Secondary windows have header-bar close buttons, and infrequent top-bar and
  composer actions are grouped into compact **Tools** and **More** menus.
- Loop guard hits show a **Diagnose** banner above the chat. The diagnostic
  window identifies the loop kind, shows the current model and limits, and
  suggests whether to lower effort, change tool profile, or start a new chat.
- Long local chats automatically promote to a temporary 49,152-token CPU-KV
  profile before the default 80%-of-budget compaction point. The profile holds
  for the active chat and resets when the chat changes, the model changes, or
  Vega closes.
- Stop aborts the running agent immediately.
- Approvals: **Deny**, **Until done**, and **Approve**. Until done is the Enter
  default and lasts for the current run.
- libspelling spell check with suggestions.

### Models

- Installed GGUF cards with active-model highlighting.
- Model cards show alias, size, quantization, and vision capability; the
  active card adds context and the vision projector path. **Details** shows
  shard presence, the projector/extra shard, and tuning. Vocabulary files are
  not shown as selectable models.
- Restart the active model through `sirius-harness-modelctl`.
- Hugging Face GGUF repository search.
- File picker with size, download progress, and cancel.
- Downloads are not loaded automatically; select the model card afterward.

### Tools and settings

- Agent effort (Off, Low, High, Max) and session permission controls:
  Read Only, Workspace write (default), Accept edits (asks before shell unless
  permission prompts are disabled), and Full Access (confirmed per session and
  never persisted).
- Web research is opt-in through **Settings → Agent**. It enables `web_search`,
  `web_fetch`, and `web_download` with source-citation guidance. Downloads stay
  inside the workspace. The shared default-on **Disable permission prompts**
  switch, a session's Until done choice, or `--yes` bypasses approval dialogs.
- Documents manager for adding files/folders or opt-in code folders to a local
  per-workspace index, background indexing progress, reindex/remove controls,
  and opt-in document retrieval in chat.
- Local runtime panel showing service health, active model, context,
  quantization, slots, vision projector, and last tune results, with
  Start/Stop/Restart/Refresh controls and a setup check.
- Performance dashboard with cold/warm benchmark history, last tune results,
  and an on-demand benchmark run.
- Local-first by default; **Settings → Remote providers** opts into a built-in
  or custom OpenAI-compatible provider for chat requests, with a full custom
  provider manager, model discovery, ordering, managed-profile selection, a
  connection test, and an optional stop-local-runtime policy while remote mode
  is active.
- MCP server, tool, and failure browser with reload, failure reporting, and
  per-server Verify.
- Each server shows `running` or `idle`. `idle` is healthy: servers start on the
  first tool call, so nothing spawns at startup.
- Skills and plugins switches, persisted in
  `~/.config/sirius-harness/gtk-disabled.json`.
- Themes: System, Light, Dark, Sepia, Golden Sand, Xterm, Dracula, Nord,
  Catppuccin Frappe, Everblush, Horizon, IR Black, plus custom GTK XML themes.
- Font family, text size, and window size.
- Help, diagnostics, version information, and copy buttons.

## Lyra

Lyra is the local-model edition of Deneb.

### Chat and sessions

- Same Deneb chat, workspace, tool, and export interface.
- Markdown chat, reasoning and tool cards, work-detail/collapse controls, text
  and image attachments, emoji picker, stop, undo, approvals, per-message
  feedback, branch from response, copy chat, and spell check.
- Workspace tabs, full-message search with snippets, pin/rename/delete, select
  all, bulk export/delete, and Markdown/JSON/HTML/text export.
- Compare exactly two selected chats side by side.
- Side-by-side local model comparison with the same prompt and automatic
  restoration of the original selection.
- Shared/cloud session sync through a chosen folder, with owner namespaces and
  shared-session import; optional hosted sync with authenticated accounts.
- Prompt & workflow library shared with Vega, with built-in/user prompt
  templates and named workflow presets.
- Loop guard hits show the same clickable **Diagnose** banner and **Loop
  diagnostics** window as Vega (also available from the command palette),
  including the loop kind, current limits, and suggested next steps.
- Long local chats promote to a temporary 49,152-token CPU-KV profile before
  the 80%-of-budget compaction point. The profile stays with the active chat
  and resets when the chat or model changes, when the backend restarts, or
  when Lyra closes.

### Local models and runtime

- Model cards show alias, size, quantization, and vision metadata; **Details**
  shows every shard, the projector, and the extra PLE shard.
- **Use model** switches llama-server immediately and restarts Lyra.
- Hugging Face GGUF search, file listing, install, download progress, and
  cancel.
- Local runtime status with service health, context, quantization, slots,
  vision projector, last tune results, Start/Stop/Restart/Refresh controls,
  and a setup check.
- Performance dashboard with cold/warm benchmark history, last tune results,
  and an on-demand benchmark run.

### Workspace, tools, and agent controls

- File browser/editor with unified/split diff and per-hunk accept/reject, image
  browser, command palette, MCP Verify, memory, scheduled tasks, tool calls,
  subagent status/terminate, skills/plugins, and tunables.
- Effort selector, agent teamwork, orchestrator mode, plan mode, edit
  permissions, and per-repository Git allowlist.
- Opt-in web research with search, page fetch, and downloads governed by the
  shared permission-prompt setting.
- Documents manager and local hybrid document retrieval for explicitly added
  files, folders, and opt-in code folders, with background indexing progress.

### Providers, appearance, and diagnostics

- Local llama.cpp is the default; **Settings → Remote providers** opts into
  built-in or custom OpenAI-compatible providers, including the provider
  manager, keychain-backed custom keys, connection testing, and an optional
  stop-local-runtime policy while remote mode is active. Local-only mode hides
  remote providers, custom-provider management, and their settings.
- Help & diagnostics panel with runtime status, a model-server probe, update
  checks, and troubleshooting guidance.
- Custom CSS themes, screen-size control, feedback/branch actions, and a
  Vega-family crescent icon with a plum, amber, ivory, and aqua palette.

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

The shared engine also enforces the persistent Git repository allowlist used
by **Settings → Git permissions** in all four apps.

App-specific UI, provider selection, packaging, and defaults stay in each app.
