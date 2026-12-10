# Troubleshooting

## Flatpak remote or signature errors

Re-add the remote with the current public key:

```bash
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg

sudo flatpak remote-delete --system deneb-electron 2>/dev/null || true
sudo flatpak remote-delete --system vega-gtk 2>/dev/null || true

sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  vega-gtk https://jonathonp3.github.io/sirius-os-harness/vega-gtk/vega-gtk.flatpakrepo
```

Use the same pattern for `deneb-electron` and its repository URL.

## Vega GTK cannot reach a model

```bash
systemctl --user status llama-server
curl -sS http://127.0.0.1:8080/health
```

Start or restart the service:

```bash
systemctl --user restart llama-server
journalctl --user -u llama-server -n 100 --no-pager
```

## Model switch fails or rolls back

Check the selected file:

```bash
cat ~/.config/sirius-harness/selected-model.json
```

Check the helper and the service:

```bash
~/.local/bin/sirius-harness-modelctl list
~/.local/bin/sirius-harness-modelctl select /path/to/model.gguf
journalctl --user -u llama-server -n 100 --no-pager
```

The GTK app waits in the background; it does not need to restart. The old model
is restored if health checks fail.

## Hugging Face download issues

- Confirm the file ends in `.gguf`.
- Check free space in `~/.local/share/llama.cpp/models`.
- Cancel and retry if the progress bar stops.
- Gated repositories need `HF_TOKEN` or `~/.cache/huggingface/token`.
- Close and reopen Models after installation to see the new GGUF card.

## Spelling does not work

Install a Hunspell dictionary such as `hunspell-en` on the host, then restart
Vega GTK. The app uses libspelling and falls back through `en_US`,
`en_GB`, and `en`.

## MCP server shows "idle"

This is normal, not a fault.

MCP servers start lazily. At startup the harness reads each server's tool
schemas from the on-disk cache (`~/.local/share/sirius-harness/mcp-tools/`) and
does **not** spawn the process. The server is fully configured and every tool is
callable; it simply has no process until a tool is actually called.

The MCP panel reports one of two states per server:

| State | Meaning |
| --- | --- |
| `running` | The process or HTTP client is live. |
| `idle` | Configured, tools known, nothing spawned yet. Healthy. |

Press **Verify** on a server to start it and re-list its tools immediately. The
panel then shows `running` and the tool count it just read. Verify is the only
thing that starts an idle server without a tool call.

Chat never probes MCP servers to report status. A server starts when, and only
when, the model calls one of its tools. This keeps startup fast and avoids one
process per configured server sitting idle.

## MCP tools fail

Press **Verify** on the failing server. Confirm the configured server command
exists on the host and is executable. The MCP panel lists the server, transport,
state, tools, and failure text. A failure entry means the server could not be
started at all; `idle` means it is configured and waiting for a call.

## Text looks too small

Open **Settings → Appearance → Text size**. The minimum is 10 pt; 12 pt is the
default. Settings values and diagnostics have Copy buttons.

## AppImage update

The AppImages use GitHub Releases. Every product publishes to one consolidated
release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

Gearlever update source:

```text
Type:        GitHub Releases
Repository:  jonathonp3/sirius-os-harness
Release tag: latest
File:        <Product>-*.AppImage
```

The release publishes, for each product:

```text
*.AppImage
*.AppImage.zsync
```

If an update does not appear, confirm the installed AppImage came from the
`latest` release, not an older local copy. Check what GitHub considers latest:

```bash
gh api repos/jonathonp3/sirius-os-harness/releases/latest \
  --jq '.tag_name, (.assets[] | .name)'
```

It must print `latest` and list the AppImage and `.zsync` for the product you
are updating. `found 0 possible file targets` in the Gearlever log means the
`latest` release has no filename matching that product's update pattern.

## GNOME Software

GNOME Software reads the AppStream metadata installed by the Flatpak. Refresh
the Flatpak metadata:

```bash
flatpak update --appstream
```

If the app is missing, confirm the remote is present:

```bash
flatpak remotes --system
flatpak remote-ls --system vega-gtk
```

## Logs

```bash
flatpak run org.jonathonp3.Vega.Gtk
flatpak run org.siriusos.Deneb.Electron
```

For the local model service:

```bash
journalctl --user -u llama-server -n 100 --no-pager
```

## Tool-step limit

An error like:

```text
reached tool-step limit (32) without a final answer
```

means the model kept calling tools without producing a final response. This is
common with small models on multi-tool tasks such as PhotoCraft. Start a new
chat, simplify the task, or raise the limit:

```bash
HARNESS_MAX_STEPS=48 ~/Downloads/VegaGtk-1.0.1.AppImage
```

The default is 32. `HARNESS_MAX_STEPS` is honoured by Vega GTK, Lyra Electron and
Deneb Electron; the Electron apps pass it through to the bundled backend, so set
it in the environment before launching the AppImage. A higher limit does not
guarantee a correct final answer; the verification policy in
[Verification and routing](verification-routing.md) still applies.

### Local prompt budget

Vega's local governor defaults to the host llama-server context of
**32,768 tokens**, not the old hardcoded 16k. Every app honours an override:

```bash
HARNESS_CONTEXT_LIMIT=16384 ~/Downloads/VegaGtk-*.AppImage
```

`HARNESS_CONTEXT_LIMIT` is read by Vega GTK, Altair Native, Deneb, Lyra and the
CLI. The CLI also accepts `--context-limit`. The override must not exceed the
`--ctx-size` used by `llama-server`; the governor clamps it to the window the
server advertises.

A `prompt exceeds the local budget` error means the prompt did not fit after
trimming. Before starting a new chat, check the notice line the agent prints —
`context: dropped N old turn(s), truncated M tool result(s)` — because a chat
that used to resume may now fit. If it still does not:

1. start a new chat, or
2. resume the old one and let compaction run, or
3. reduce pasted content and old logs.

Two defects made this error appear on chats that actually fit, both fixed in
the 2026-12-10 builds:

- **Compaction was not replayed on load.** The agent wrote a `compaction` event
  after summarising history, then `load_messages` skipped it on resume and
  re-fed the full pre-compaction transcript. One reported session had 12
  compactions and reloaded at ~1.04M estimated tokens; replaying them brings it
  to ~3.6k. The chat pane still shows every message, because the display view
  and the prompt view are now separate (`load_messages` vs `load_for_model`).
- **The drop-oldest-turns loop never ran.** A resumed history is
  `[system, user, …]`, so the first user message is always at index 1 and the
  loop stopped there, dropping nothing in any app. It now drops whole turns and
  never separates a `tool_call` from its `tool_result`.

The estimate is also no longer pessimistic. It previously divided the prompt by
2 characters per token; measured against the local tokenizer this corpus runs at
~3.2 overall (tool output is denser than prose), so the divisor is now 3 and the
figure lands near the real token count instead of 1.6x above it.

### Subagent step limits

Subagents have their own budget. The default is now **24 steps**, with an
allowed range of 8–64:

```bash
HARNESS_SUBAGENT_MAX_STEPS=32 ~/Downloads/VegaGtk-*.AppImage
```

An explicit `max_turns` on a delegated task overrides the environment value.
If a subagent hits its limit during discovery, the parent should take over and
reuse any `discovery.md` or evidence artifact rather than repeating the work.
Async orchestrator subagents now have a floor of 16 turns, so a requested
`max_turns: 8` cannot leave a child unable to recover from one malformed tool
call.

### Waiting and compaction loops

Do not poll a subagent repeatedly. `wait_subagents` waits once for the requested
timeout, then returns the task states and a warning. After a timeout:

1. inspect the task detail and its expected artifact;
2. if the task failed or is stuck, terminate it;
3. reassign a narrower task or report the blocker.

The agent now applies a six-step cooldown between compactions. Previously a
context that was already above the compaction threshold could compact on every
step, repeatedly replacing recent evidence with the same stale summary.

Subagent status also shows every task owned by the parent session, not only
tasks matching the current plan id. A freshly spawned implementation task can
therefore no longer disappear behind an older discovery task.

Workflow steps have a separate budget, default **16 steps** and range 4–48:

```bash
HARNESS_WORKFLOW_MAX_STEPS=32 ...
```

Prefer a narrower task or a batched discovery command over raising these values
indefinitely; larger budgets increase model time and KV-cache use.

Vega now detects the same tool call repeated with identical arguments. After
three repeats it asks the model to stop and answer; after six it aborts with a
`tool loop detected` error. If this happens on structured PhotoCraft work, switch
that task to the Host 9B or simplify the spec; a 4B model may ignore the required
tool sequence entirely.

## Related

- [Installation](install.md)
- [Features](features.md)
- [Models and providers](models.md)
- [Verification and routing](verification-routing.md)
