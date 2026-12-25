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
      "endpoint": "http://<worker-lan-ip>:8080",
      "model": "Qwen3.5-4B-Q4_K_M.gguf",
      "classes": ["bulk", "draft"],
      "slots": 4
    }
  ]
}
```

Optional worker fields:

```text
api_key      bearer token for the model endpoint
agent_token  bearer token for the worker-agent API
timeout      request timeout in seconds
```

`agent_token` is sent on capacity, lease create, renew, and release. It is
separate from the model endpoint's `api_key`.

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

# Coding with thinking explicitly enabled
~/.local/bin/sirius-worker-pool dispatch \
  --class bulk \
  --thinking on \
  --reasoning-effort high \
  --prompt 'Debug this failure and explain the fix: ...'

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
session_id   optional affinity key for prompt-cache locality
system       optional system prompt
max_tokens   class default below
max_completion_tokens / max_output_tokens  aliases for max_tokens
thinking     true | false
reasoning_effort  off | low | medium | high | xhigh
reasoning_budget_tokens  integer
profile      coding | thinking | instruct
temperature, top_p, top_k  optional sampling overrides
```

Any one token-limit alias is accepted. Supplying two different values is
rejected instead of guessed. The default cap is `8192`; set `max_tokens_cap`
in the pool config to change it.

## Reasoning policy

Reasoning is no longer a single global request shape.

| Class | Thinking | Effort | Sampling |
| --- | --- | --- | --- |
| `bulk`, `draft` | off | off | coding: 0.2 / 0.9 / 20 |
| `reasoning` | on | high | thinking: 1.0 / 0.95 / 20 |
| `review` | on | medium | thinking |
| `planning` | on | high | thinking |
| `verify` | on | medium | thinking |

The `reasoning` class is the explicit high-effort path. Coding defaults to
thinking off, because a reasoning model that spends its whole output budget on
`<think>` produces no usable code.

Jobs can override the class policy:

```json
{
  "prompt": "Fix this parser and explain the edge cases",
  "class": "bulk",
  "thinking": true,
  "reasoning_effort": "high",
  "reasoning_budget_tokens": 1200,
  "max_tokens": 2500
}
```

Sampling is no longer hard-coded to `temperature: 0.0`. The pool uses the
coding/thinking profiles above unless a job overrides them.

On `finish_reason: length`, the pool retries once:

```text
thinking job → thinking off, effort off
coding job   → same profile with a larger budget
```

If the retry still ends at `length`, the result is marked:

```text
ok: false
truncated: true
gate: failed-truncated
```

Every result records:

```text
thinking
reasoning_effort
reasoning_budget_tokens
profile
attempt_count
retried
first_finish_reason
reasoning_chars
answer_chars
reasoning_tokens_est
answer_tokens_est
completion_tokens
prompt_tokens_actual
predicted_tokens_actual
prompt_ms
predicted_ms
prompt_per_second
predicted_per_second
cache_tokens
draft_tokens
draft_accepted
```

The `_actual` and rate fields come from llama.cpp-style `timings` when
available. The pool renews the lease every 60 seconds while a request is in
flight, so a long request does not outlive its original 300-second lease.

`session_id` is an affinity hint, not a capacity lease. Reusing the same key
keeps a conversation on the same worker where possible, preserving that
worker's prompt cache.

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

### Dynamic capacity

Before choosing a worker, the pool checks the worker agent's
`/v1/capacity` response. Workers with:

```text
accepting: false
```

are skipped, so a busy PC is not selected just because it advertises a class.
If every worker for a class is busy, the dispatch fails with:

```text
no accepting worker for class '<class>'
```

The pool uses each accepting worker's advertised `slots` as its concurrency
limit. When more PCs are idle, more slots become available automatically; when
they become active, capacity is withdrawn.

## Subagents vs workers

DSH subagents are created by the Host agent. Their **model inference** can now
run on a worker, while all tools, file writes, approvals, and verification stay
on the Host.

For each child, the Host:

1. Reads `~/.config/worker-pool/workers.json`.
2. Checks candidate workers through `/v1/capacity`.
3. Picks a worker that is `accepting: true` and serves the requested class.
4. Acquires a `/v1/lease` slot.
5. Runs the child agent with the Host workspace/tools but the worker's
   `endpoint` and `model`.
6. Releases the lease and returns the child result to the parent.

`max_children` now defaults to `12`, but the runtime cap is:

```text
min(max_children, current accepting worker slots)
```

With three idle 4B PCs, that can be up to 12 children. With one PC3 14B slot, it
is one child. If no remote worker is accepting, the child falls back to the
Host model.

When one assistant turn contains multiple `subagent` calls and no other tools,
the Host runs those children concurrently. Each child leases its own worker
slot and the results are returned to the parent in the original tool-call order.
If a turn mixes `subagent` with other tools, the calls run sequentially so tool
side effects stay ordered.

The child limit is reserved before the batch starts, so parallel children cannot
oversubscribe the parent's capacity. Requests beyond the current worker slots
are run sequentially and re-check capacity first.

## Hybrid parent and local workers

A remote API model can be the parent while local Qwen workers perform subagent
inference. This lets DeepSeek plan, review, and handle difficult engineering
while cheaper local inference handles bulk work. All tools, file writes,
approvals, and the verification gate still run on the Host.

1. Start the local model endpoint and worker agent, and make sure
   `~/.config/worker-pool/workers.json` lists the worker with its
   `agent_endpoint` and supported `classes`.
2. In Vega, enable **Settings → Remote providers**, select a DeepSeek remote
   profile, and keep **Settings → Agent → Tool profile** on **Lean**.
3. Enable **Agent teamwork** if DeepSeek should also edit directly; enable
   **Orchestrator mode** if it should plan and delegate every implementation
   task.
4. In Lyra, first enable **Settings → Remote providers**, select the DeepSeek
   profile, then apply the same Agent settings and restart if required.

The subagent `role` selects the worker class:

| Subagent role | Worker classes tried |
| --- | --- |
| `bulk`, `draft` | `bulk`, `draft` |
| `review` | `review`, `reasoning` |
| `verify` | `verify`, `review` |
| `reasoning` (default) | `reasoning`, `review` |

The parent model is instructed to set the role to match the work. A worker is
eligible only for the classes it advertises: for example, `pc2-9b` serves
`bulk` and `draft`, so reasoning, review, or verify subagents do not run there.
Those roles go to workers advertising the matching class, or fall back to the
parent model when none accepts.

Use `sirius-worker-pool workers` to check which workers are accepting. If no
worker accepts, the child falls back to the parent model, which shifts that
inference back onto the API bill. The host worker agent's admission checks
reject work while its user is active; use idle machines, or lower
`idle_seconds` only when you accept GPU contention on the active machine.

Altair does not expose the agent teamwork or orchestrator controls. Use Vega
for this hybrid setup. A hand-edited Altair profile can set `max_depth` and
`max_children`, but that is not exposed in its UI.

## Token defaults and truncation

`max_tokens` is optional. When omitted, the pool uses a class default:

```text
bulk       1200
draft      1200
planning   2000
verify     2000
reasoning  3000
review     3000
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
reason, truncation, reasoning/answer estimates, retry count, duration, and
error. It does not store prompt or response text.

## Agent-turn benchmark

`scripts/worker-pool/agent_turns_bench.py` runs real multi-turn agent sessions
over a temporary copy of the repository. The model can call:

```text
read_file
grep
edit_file
run  (python3 -m py_compile or git diff only)
```

Run one session:

```bash
python3 scripts/worker-pool/agent_turns_bench.py \
  --session plugin-mcp \
  --reps 3 \
  --max-turns 6 \
  --max-tokens 3000
```

The output records per-turn finish reason, truncation, reasoning/answer token
estimates, actual engine timings, tool-call count, and duration. `--reps`
repeats the fixed prompt set for mean/spread comparisons. Edits happen only in
the temporary workspace.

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
