# Direct tool-provider spike

Branch: `spike/vega-direct-api`

This is a lower-risk experiment, not a replacement for the current MCP path.
It tests whether moving a small MCP wrapper in-process removes transport
failures without changing the model-facing tool-call contract.

## What changes

With the flag below, two configured MCP servers are replaced by direct Rust
calls inside `harness-engine`:

| MCP server | Direct tool name | Implementation |
| --- | --- | --- |
| `web` | `mcp__web__render_validate` | runs `~/.local/bin/sirius-render-validate` directly |
| `orchestrator` | `mcp__orchestrator__orchestrate` | runs `~/.local/bin/sirius-orchestrator` directly |

The tool descriptions, input schemas and call names are unchanged. The model
still emits normal tool calls; only the execution path changes. The MCP servers
are skipped at `mcp::load` for the enabled names, so they do not appear in the
MCP panel.

## Enable

```bash
export HARNESS_DIRECT_TOOLS=web,orchestrator
vega-gtk
```

Also accepted:

```bash
HARNESS_DIRECT_TOOLS=all
HARNESS_DIRECT_TOOLS=web
HARNESS_DIRECT_TOOLS=1
```

With the variable unset, behavior is unchanged.

## Why two wrappers

Both servers are thin MCP transports over existing CLI programs. They are the
smallest useful test of the transport change; worker-pool and PhotoCraft are
larger and remain on MCP.

The direct provider deliberately keeps the same policy boundary:

- the call still requires `--tool-policy full` (or `--allow-shell`);
- the existing session permission checks and dry-run path still apply;
- command timeouts match the underlying tools (180 s web, 900 s orchestrator)
  instead of MCP's generic 60 s request timeout;
- command stderr is captured in the returned error.

## Not in this spike

- No change to llama.cpp, the model endpoint, or the agent loop.
- No change to the model-facing tool-call format.
- No TypeScript sandbox and no code execution.
- No change to the default MCP path.

## Verify

```bash
cargo test -p harness-engine direct:: --lib
cargo test -p harness-engine
cargo check -p vega-gtk
```

The direct unit tests cover flag parsing, JSON return handling and failed
orchestrator reports. A later comparison run can use the same Vega task
prompts with the flag on and off.
