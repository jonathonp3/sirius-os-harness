# Lyra

Lyra is the local-model Electron app. It keeps Deneb's
interface and switches the harness to the local llama.cpp provider:

```text
provider: local
endpoint: http://127.0.0.1:8080
remote providers: hidden by default; opt-in available
app profile: vega
```

The local llama.cpp server must already be running. Vega's
`sirius-harness-modelctl` helper and model switcher use the same endpoint and
model store.

## Build

Build the shared backend once:

```bash
cargo build --release -p harness-desktop
```

Then:

```bash
pnpm install
pnpm --filter @sirius/lyra-ui build
cd apps/lyra/desktop
npm install
npm run dist
```

The AppImage is written to `apps/lyra/desktop/release/Lyra-0.1.0.AppImage`.

## Configuration

Lyra stores its own settings in `~/.config/lyra`. Its bundled registry is
`apps/lyra/config/models.json`; the default profile is `local-qwen`.

## Settings

The settings panel is local-first:

- **Models** lists installed GGUF models with alias, size, quantization, and
  vision metadata. **Details** shows every shard, the projector, and the extra
  PLE shard. **Use model** switches llama-server immediately and restarts Lyra.
- **Hugging Face** searches GGUF repositories, lists their GGUF files, downloads
  an install, and shows download progress.
- **Work details** controls how reasoning and tool steps are shown; **Collapse
  work details** closes them on completion or on the next message.
- **Web research** enables web search, page fetch, and approval-gated downloads.
- **Docs** manages a local index of explicitly added files, folders, and opt-in
  code folders, with background progress; **Use documents in chat** controls
  whether retrieved passages are sent.
- **Library** shares prompt templates and workflow presets with Vega.
- **Compare** selects two chats in the sidebar to view their transcripts side by
  side. **Compare models** runs the same prompt on two local models and restores
  the original selection.
- **Performance** shows benchmark/tune history and can run a new benchmark.
- **Composer** has an emoji picker that inserts at the caret, alongside
  attachments, images, copy-chat, and the prompt library.
- **Sync** supports a chosen cloud-synced folder or an authenticated hosted
  server, and lists shared sessions from other owners/accounts.
- **Remote providers** is an explicit opt-in. It reveals remote built-in
  providers, the provider manager, and the secrets file path. Turning it off
  returns to local-only mode.

## Chat behavior

- Loop guard hits show a clickable **Diagnose** banner above the chat. It opens
  the **Loop diagnostics** window with the loop kind, current model/limits, and
  suggested next steps; the same window is available in the command palette.
- Long local chats promote to a temporary 49,152-token CPU-KV profile before
  the 80%-of-budget compaction point. The profile stays with the active chat
  and resets when the chat or model changes, when the backend restarts, or when
  Lyra quits. `HARNESS_CONTEXT_LIMIT` below 49,152 prevents promotion.

The composer's **Copy chat** button (also available from the command palette)
copies the role-labelled transcript to the system clipboard.
