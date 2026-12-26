# Tunables: budgets, sampling and timeouts

These are the values that get changed when a session truncates, loops, or feels
slow. They live in the engine so one edit reaches every app. This page is the
exact procedure for changing them, whether you are an agent or the maintainer.

## Where the values live

All of them are in `crates/harness-engine`:

| Knob | Where | Default | What it changes |
| --- | --- | --- | --- |
| `DEFAULT_MAX_STEPS` | `src/agent.rs` | 32 | model/tool steps per turn |
| `DEFAULT_MAX_TOKENS` | `src/agent.rs` | `0` (auto) | completion cap per model call; derived from the server window |
| `DEFAULT_TEMPERATURE` | `src/agent.rs` | 0.0 | sampling temperature |
| `SessionTunables::chat()` | `src/agent.rs` | depth 0, children 0 | no delegation |
| `SessionTunables::orchestrator()` | `src/agent.rs` | depth 2, children 4 | delegation |
| `providers::LOCAL.max_tokens` | `src/providers.rs` | `DEFAULT_MAX_TOKENS` | local provider default |
| `Spec::temperature()` | `src/providers.rs` | 0.0, Kimi 1.0 | per-provider sampling rule |
| `providers::LOCAL.context_limit` | `src/providers.rs` | 32768 | prompt window for local |
| remote provider caps | `src/providers.rs` | 4096–8192 | per-API ceiling |

`SessionTunables::resolve` applies overrides in one order for every app: an
explicit flag or profile value, then the `HARNESS_*` environment, then the
provider's own cap, then these defaults.

## Who reads them

| Front end | Path into the engine |
| --- | --- |
| Vega | `apps/vega/src/main.rs`, via `SessionTunables::for_mode(mode).resolve(None, None, None)` |
| Lyra | `harness-desktop` backend (`harness-desktop serve`) → `crates/harness-cli/src/lib.rs` → `SessionTunables::chat().resolve(..)` |
| Deneb | the same `harness-desktop` backend Lyra uses |
| Altair | `apps/altair/src/main.rs`; remote only, caps from the provider table |

An engine change therefore reaches Vega, Lyra and Deneb at once. What the app
configs still differ on — approver, plugins, MCP servers,
`hide_tool_result_get`, UI state — is deliberately app-specific; see the parity
rule in [Build and release process](build-and-release.md).

## Change a default

1. Edit the constant or the `SessionTunables` constructor in
   `crates/harness-engine/src/agent.rs`. Provider ceilings live in
   `src/providers.rs`; `LOCAL` inherits `DEFAULT_MAX_TOKENS`.
2. If the value must stay overridable at runtime, add it to
   `SessionTunables::resolve` rather than to one app's config.
3. Run the tests:

   ```bash
   cargo test --workspace
   ```

   `agent::tunables_tests` asserts the chat and orchestrator defaults, the
   override precedence, and that the governor is built from the same token
   budget.
4. Build both app binaries to be sure each configuration still compiles:

   ```bash
   cargo build --release --locked -p vega -p harness-desktop
   ```

5. Bump the version only if you intend to ship, then commit and push. CI builds
   the AppImages from source.
6. Verify from the published artifact, never from the build log.

Do not build an AppImage locally; step 4 is verification only.

## Try a value without rebuilding

Both app paths honour the environment, so an experiment needs no code change:

```bash
HARNESS_MAX_TOKENS=8192 ./target/release/vega
HARNESS_MAX_TOKENS=8192 ./target/release/harness-desktop serve --port 8797 --token dev
```

| Variable | Read by | Default | Effect |
| --- | --- | --- | --- |
| `HARNESS_MAX_TOKENS` | engine tunables (Vega, Lyra, Deneb) | 1536 | completion cap |
| `HARNESS_MAX_STEPS` | Vega, CLI, Altair | 32 | steps per turn |
| `HARNESS_TEMPERATURE` | CLI, Vega via tunables | 0.0 | sampling |
| `HARNESS_MAX_CHILDREN` | engine tunables | 4 in orchestrator, 0 in chat | concurrent subagents |
| `HARNESS_MAX_DEPTH` | engine tunables | 2 in orchestrator, 0 in chat | nested delegation |
| `HARNESS_CONTEXT_LIMIT` | Vega, Altair, CLI | model's `n_ctx` | prompt window |
| `HARNESS_MAX_OUTPUT` | engine tool layer | 100000 | characters of tool output kept |
| `HARNESS_BASH_TIMEOUT` | engine tool layer | 300 | bash timeout, seconds |
| `HARNESS_SUBAGENT_MAX_STEPS` | engine | 24 | child step ceiling |
| `HARNESS_WORKFLOW_MAX_STEPS` | engine workflow | 16 | workflow step ceiling |
| `HARNESS_AUTO_WAIT_SECONDS` | engine | 120 (max 900) | wait for child tasks |

## Verify the change

### Reasoning and the output budget

Local reasoning models emit `reasoning_content` before the final `content`. Both
count against **Max output tokens** (`max_tokens` / `--predict`). With a high
reasoning effort, the model can consume the entire 2,048-token allowance while
thinking, finish with `finish_reason: length`, and have no room left for an
answer. That is why the reasoning trace can look cut short and the reply can be
empty.

The agent now retries that exact case once with extended reasoning disabled, so
the turn still produces an answer. The first reasoning trace remains visible;
the retry does not add another reasoning block.

The collapsed `Thinking · …` row is intentionally a one-line summary capped at
120 characters. Click it to show the full trace. **Collapse work details → On
completion** closes work rows when the answer finishes; set that to **On next
message** if you want them to stay open.

To allow longer thinking, raise **Max output tokens** (or `HARNESS_MAX_TOKENS`)
or lower **Reasoning effort**. Raising the output allowance reduces the prompt
budget by the same amount.

Sessions record per-turn metrics, which is the quickest way to confirm a budget
took effect:

```bash
jq -r 'select(.type=="turn_metrics" and .finish_reason != null)
  | "\(.step) \(.finish_reason) \(.completion_tokens)/\(.prompt_tokens) cache=\(.cache_hit_rate)"' \
  ~/.local/share/sirius-harness/vega/sessions/*.jsonl | tail -5
```

- `finish_reason length` means the completion hit the cap. The chat also prints
  a notice naming the limit.
- `cache_hit_rate` shows llama.cpp prompt-cache reuse: 0 on the first turn, then
  normally above 0.8 and often near 0.99. If it stays near 0 after the first
  turn, the prompt prefix is changing every turn — fix that before raising
  token limits.

## Measure before and after tuning

Changing a tunable without a measurement is guessing. `sirius-harness-health`
carries a llama.cpp benchmark that both Vega and Lyra use through the same
helper:

```bash
~/.local/bin/sirius-harness-health --bench
```

Each app's `setup-assets.sh` installs the helper; to install it alone, copy
`apps/vega/assets/helpers/sirius-harness-health` into `~/.local/bin` with
mode 755.

It sends one fixed passage twice — once with a unique prefix (cold) and once
reusing it (warm) — and reads llama.cpp's own timings:

| field | meaning |
| --- | --- |
| prefill tok/s | prompt processing speed; what long contexts and cache misses cost |
| decode tok/s | generation speed; what you feel while reading |
| prompt tokens | tokens actually processed — the warm run is smaller when the cache is reused |
| wall | end-to-end time including the client round trip |

The run also records one JSON line to
`~/.local/share/sirius-harness/llama-health.jsonl` with model, quant, `n_ctx`,
slots, `ctx_size`, `gpu_layers` and both runs, so a tuning change can be
compared against the previous reading instead of remembered. Use
`--json` for machine output and `--no-record`/`--tokens N` to keep an
experiment out of the history or change its length.

Sample output on a 35B IQ3_XXS model at 32k context, 99 GPU layers:

```text
cold       prefill  551.4 tok/s  (382 tok)
           decode    57.9 tok/s  (64 tok)
warm       prefill  786.6 tok/s  (336 tok)
           decode    68.9 tok/s  (64 tok)
```

A benchmark occupies llama.cpp's only slot, so run it when no chat is
streaming. Compare decode between runs to judge GPU layers or batch settings;
compare prefill and warm-vs-cold `prompt tokens` to judge context size, KV-cache
quantisation, or anything that disturbs the prompt prefix.

## Provider prompt caching

Remote APIs (DeepSeek and OpenAI-compatible routes) cache the prompt prefix and
bill cache-hit tokens at a lower rate. That only pays off while the prefix is
byte-identical from turn to turn: the system prompt, the tool list, and every
earlier message. `crates/harness-engine/tests/prompt_stability.rs` guards this
by comparing the wire bodies of consecutive turns, and the history repair keeps
interrupted exchanges stable instead of rewriting them.

Measured on this machine: 4,576 remote turns, 835.8M cached of 851.9M prompt
tokens (98.1%). Confirm it still holds:

```bash
jq -r 'select(.type=="turn_metrics" and .cached_tokens != null)
  | "\(.step) cached=\(.cached_tokens) prompt=\(.prompt_tokens)"' \
  ~/.local/share/sirius-harness/sessions/*.jsonl | tail -5
```

`cached=0` on the first turn of a session is expected. `cached=0` on every turn
means the prefix is changing — fix that before raising limits, because a broken
cache costs full price for the whole conversation every time.

## Orchestrator mode and concurrent subagents

Orchestrator mode is one shared setting, not a per-app toggle:
`~/.config/sirius-harness/agent-mode` holds `chat` or `orchestrator`, and Vega
GTK, Lyra and Deneb all read and write it. Vega's older
`gtk-orchestrator` file is still read when the shared file is absent, and
`HARNESS_MODE` overrides the file for a single run.

In that mode the agent delegates instead of editing: `subagent` is the only
implementation path, children get `max_depth 2`, up to `max_children 4` and a
automatic reply budget (`SessionTunables::orchestrator`), and the
parent's final report is checked against failed child tasks.

Running two or three children *concurrently* needs the model server to have
slots for them. `sirius-harness-llama-start` passes `--parallel` from
`HARNESS_LLAMA_PARALLEL` (default `1`), so at the default the children queue:
they all complete, but one at a time. To run them in parallel:

```bash
# ~/.config/systemd/user/llama-server.service.d/20-ctx.conf
Environment=HARNESS_LLAMA_PARALLEL=3
```

```bash
systemctl --user daemon-reload
systemctl --user restart llama-server
```

llama.cpp divides the context window across slots, so 3 slots at `n_ctx 32768`
leave about 11k per child (measured: `total_slots 3`, `n_ctx 11008`), and every
slot costs KV-cache VRAM. Check `/props` (`n_ctx`, `total_slots`) and
`sirius-harness-health --bench` after the change; if children start compacting
immediately, raise `ctx_size` or lower `max_children`.

The number of children the engine will dispatch is `HARNESS_MAX_CHILDREN`
(4 in orchestrator mode by default); lowering it to the slot count avoids
queueing work that cannot run yet.

Slots buy progress, not throughput. Measured with three concurrent requests:
all three overlapped (1.56 s total, 1.55 s each) versus 1.18 s run serially,
because the graphics card is still the ceiling and per-request latency rises
under contention. Subagents spend most of their time waiting on tools, file
reads and other children, so three slots let an orchestration advance while
one child is blocked — that is the gain. Expect each child's context to be
smaller and watch for early compaction.

### Output and tool-result budget

Orchestrator turns spend most of their context on plans and tool logs, not on
replies, so they reserve less output than chat:

| setting | chat | orchestrator |
|---|---|---|
| default `max_tokens` | 1536 | 1536 |
| per tool result sent to the model | 4000 chars, head + tail | same |
| budget warning | — | notice at 80% of prompt budget |

The prompt budget is per slot: `n_ctx / slots − max_tokens − reserve`. On
`32768 / 2` that is `16384 − 1536 − ~1024 = ~13824` tokens; on a 12k slot
`12288 − 1536 − ~768 = ~9984`. `--max-tokens` and `HARNESS_MAX_TOKENS` still
override the default; a single-agent run that must paste a large file should
raise it, an orchestration usually should not.

Every tool result is capped at 4000 characters in the model prompt before it
enters the current turn, keeping the head and tail. The full text remains
available: the session log keeps the original, and older results can be
shortened further by context pruning.

Measured on the `merge_intervals` coding task (Host orchestrator, `32768/3`):
with the old 4096 default the run finished the work but failed its final
summary at 6530/6224 tokens; with the 2048 default the same task exited 0,
finished at 6824–7659/8272 tokens and kept a 97–99% prompt-cache hit.


## Performance notes

- `max_tokens` is a cap, not a target. Raising it costs nothing until a model
  actually writes that much, and it fixes truncated answers and half-written
  `write_file` calls.
- Lowering it does not make a model faster; it just stops it earlier, possibly
  mid-sentence or mid-JSON.
- `max_steps` bounds tool loops. Too low ends long debugging runs with "step
  limit reached"; every step is a full model call, so raising it multiplies
  wall-clock on slow local models.
- `temperature` above 0 increases malformed tool JSON. The engine repairs code
  fences, surrounding prose, trailing commas and raw newlines, and reports the
  rejected text when it cannot, but 0.0 stays the sane default for tool use.
- `max_children` and `max_depth` only matter in orchestrator mode. A local
  llama.cpp server advertises `slots` (often 1), so parallel children serialize
  and the engine falls back to running them in sequence.

## Related

- [Rebuilding and testing llama.cpp safely](llama-upgrade.md)
- [Build and release process](build-and-release.md)
- [Troubleshooting](troubleshooting.md)
- [llama.cpp and systemd setup](llama-service.md)
