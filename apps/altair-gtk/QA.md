# Altair GTK QA

Live checks use real DeepSeek/Kimi keys from `~/.config/altair/secrets.env`.
Requests are intentionally tiny; session data stays under the workspace.

## Provider matrix

```bash
cargo run --release -p altair-gtk --example live_check -- deepseek-chat kimi-k3
```

| Profile | Result |
|---|---|
| `deepseek-chat` | OK |
| `deepseek-reasoner` | OK |
| `deepseek-v4.1-flash` | OK |
| `kimi-k3` | OK — requires temperature `1.0` |

Kimi returns `400 invalid temperature: only 1 is allowed` if sent `0.0`; Altair
GTK now forces `1.0` for the Kimi provider.

## Error and lifecycle checks

```bash
cargo run --release -p altair-gtk --example qa_check -- switch
cargo run --release -p altair-gtk --example qa_check -- badkey
cargo run --release -p altair-gtk --example qa_check -- stop
cargo run --release -p altair-gtk --example qa_check -- attach
cargo run --release -p altair-gtk --example qa_check -- approval
cargo run --release -p altair-gtk --example qa_check -- ratelimit
```

Expected results:

```text
switch     DeepSeek reply, then Kimi reply on the same session; history + JSON export load
badkey     401 Unauthorized surfaced as an error
stop       partial stream then "cancelled"
attach     Kimi accepts a valid PNG and returns a description
approval   destructive rm request reaches the approver, is approved, then runs
ratelimit  429 Too Many Requests surfaced as an error
```

## Automated UI logic

```bash
cargo test --release -p altair-gtk --bin altair-gtk tests::
```

- Missing key: `build_config` returns `missing DEEPSEEK_API_KEY`.
- Export rendering: Markdown, JSON, HTML, and text outputs contain the session messages.

## MCP

```bash
cargo run --release -p altair-gtk --example qa_check -- mcp
```

MCP servers load and expose tools. MCP tools are only included when the policy is
`Full`, not `ReadOnly`. The QA call reached `mcp__web__render_validate`; the web MCP
server itself failed because the sandbox cannot write
`~/.local/share/sirius-web/runs`. Run the final MCP check in the desktop app,
where the server has normal home-directory access.

## Still manual

```text
profile combo switching mid-conversation in the GTK window
Markdown/HTML/text save dialogs
MCP tools in the desktop app with Full policy
```

## Notes

The invalid-image test earlier used a corrupt 1×1 PNG. The harness now sends a
real 2×2 PNG. That was bad test data, not an Altair bug.
