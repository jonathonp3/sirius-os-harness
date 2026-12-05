# Worker Pool

The worker pool lets the Host dispatch inference work to the three local
machines without giving those machines access to the Host workspace or tools.

```text
Host 9B     planning, verification, review
PC2 4B      bulk drafts, parallel formatting
PC3 14B     reasoning-heavy drafts, review drafts
```

Workers are **inference-only**. Every result is returned as:

```text
verified: false
gate: unverified
```

The Host still owns tool execution, file changes, and the verification gate.

For the permanent per-PC capacity and lease service, see
[Worker agent](worker-agent.md).

## Configuration

Default file:

```text
~/.config/worker-pool/workers.json
```

Create it from the example:

```bash
mkdir -p ~/.config/worker-pool
cp scripts/worker-pool/workers.example.json ~/.config/worker-pool/workers.json
```

Structure:

```json
{
  "workers": [
    {
      "id": "pc2-4b",
      "endpoint": "http://192.168.50.192:8080",
      "model": "Qwen3.5-4B-Q4_K_M.gguf",
      "classes": ["bulk", "draft"],
      "slots": 4
    }
  ]
}
```

Optional worker fields:

```text
api_key   bearer token for the endpoint
timeout   request timeout in seconds
```

## Install

```bash
install -Dm755 scripts/worker-pool/worker_pool.py ~/.local/bin/sirius-worker-pool
```

Add the MCP entry:

```json
{
  "name": "worker-pool",
  "command": "/var/home/jonathon/.local/bin/sirius-worker-pool",
  "args": ["mcp"],
  "env": {},
  "url": null
}
```

Put it in `~/.harness/mcp.json` for Vega/Local Harness and
`~/.config/lyra/mcp.json` for Lyra. Restart the app after changing MCP config.

## CLI

```bash
# Endpoint health and advertised classes
~/.local/bin/sirius-worker-pool workers

# One draft
~/.local/bin/sirius-worker-pool dispatch \
  --class bulk \
  --prompt 'Summarize this paragraph in one sentence: ...'

# Reasoning-heavy draft
~/.local/bin/sirius-worker-pool dispatch \
  --class reasoning \
  --max-tokens 1024 \
  --prompt 'Compare these two designs and list tradeoffs: ...'

# Parallel independent jobs from JSON
~/.local/bin/sirius-worker-pool dispatch-many --json jobs.json
```

`dispatch-many` input:

```json
[
  {"prompt": "Draft a changelog for ...", "class": "bulk"},
  {"prompt": "Review this approach for ...", "class": "reasoning"}
]
```

## MCP tools

```text
workers_list    endpoint, model, classes, slots, health
dispatch        one prompt, routed by class or explicit worker
dispatch_many   concurrent independent prompts
dispatch_pair   one bulk + one reasoning job, flat arguments
```

`dispatch` arguments:

```text
prompt       required
class        bulk | draft | reasoning | review | planning | verify
worker       optional explicit id
system       optional system prompt
max_tokens   default 512
```

`dispatch_pair` avoids nested arrays and is the simplest two-worker test:

```json
{
  "bulk_prompt": "Reply with exactly BULK",
  "reasoning_prompt": "Reply with exactly REASON",
  "max_tokens": 128
}
```

## Routing rules

| Class | Preferred worker |
| --- | --- |
| `bulk`, `draft` | PC2/PC4/PC5/PC6 4B, four slots each |
| `reasoning` | PC3 14B |
| `review` | PC3 14B or Yoga 9B |
| `planning`, `verify` | Host 9B |

Review and verification results still require the Host gate. A higher-class
worker is a better draft source, not a trusted authority.

Workers with the same class are selected by least active load, so PC2, PC4,
PC5, and PC6 share bulk work instead of one machine taking every request.

## Token defaults and truncation

`max_tokens` is optional. When omitted, the pool uses a class default:

```text
bulk       256
draft      512
planning   1024
verify     1024
reasoning  2048
review     2048
```

Override the defaults in the config:

```json
{
  "class_max_tokens": {
    "reasoning": 3072,
    "bulk": 256
  }
}
```

Every result carries:

```text
max_tokens
finish_reason
truncated
worker
class
```

`truncated: true` means the worker hit its token cap; do not count that result
as a quality failure. The pool appends compact, worker-keyed records to:

```text
~/.local/state/worker-pool/jobs.jsonl
```

The log records job ID, stable worker ID, class, model, token cap, finish
reason, truncation, duration, and error. It does not store prompt or response
text.

## Slot behavior

Each worker has a semaphore matching its `slots` value. `dispatch_many` can run
more jobs concurrently than a single endpoint can serve; jobs waiting on the
same worker queue on its semaphore.

PC3 advertises one slot, so parallel `reasoning` jobs serialize. PC2 advertises
four and can serve four independent bulk jobs concurrently.

## Caveats

- The PC3 14B reasoning model may emit `<think>` content before the final
  answer. Use enough `max_tokens` to reach the answer.
- Endpoints are currently unauthenticated on the LAN. Add `api_key` to the
  worker config and `--api-key` to each llama-server when hardening.
- Workers do not have the Host filesystem, approvals, MCP tools, or workspace.
  Do not ask them to edit files or run commands.
- A successful `dispatch` means the worker returned text, not that the text is
  correct.

## Verification

Use the policy in [Verification and routing](verification-routing.md) before
accepting a worker result.
