# Fleet context profiles

The goal is a usable **per-slot** context, not the largest total `-c`. The
harness budget is:

```text
per_slot = ctx_size / parallel
prompt_budget = per_slot - max_tokens - safety
```

`max_tokens` is automatic by default: `clamp(window / 8, 256, 2048)`.
The window-scaled safety reserve is `clamp(window / 16, 512, 4096)`.

| per-slot | auto max_tokens | prompt budget |
| ---: | ---: | ---: |
| 12288 | 1536 | ~9984 |
| 16384 | 2048 | ~13312 |
| 24576 | 2048 | ~20992 |
| 32768 | 2048 | ~28672 |
| 49152 | 2048 | ~44032 |

An 8k slot is too small for the agent system prompt plus a task. Use at least
12k per slot.

## Applied profiles

| Tier | Model | ctx / parallel | per-slot | KV | State |
| --- | --- | ---: | ---: | --- | --- |
| 16 GB host | Qwen4-35B IQ3 | 32768 / 1 (+ 49152 CPU-KV session fallback) | 32768 | f16 | applied |
| 16 GB Kyle | Qwen4-35B IQ3 | 24576 / 1 | 24576 | f16 | applied |
| 8 GB Lucas | Qwen3.8-9B Q4 | 12288 / 1 | 12288 | f16 | applied |
| 8 GB Cygnus | Qwen3.8-9B Q4 | 12288 / 1 | 12288 | f16 | applied |
| 8 GB Nicholas | Qwen3.8-9B Q4 | 12288 / 1 | 12288 | f16 | applied |
| Taurus 35B endpoint :8090 | Qwen4-35B IQ3 | 16384 / 1 | 16384 | offload | separate endpoint, unchanged |
| 8 GB Taurus (llama fallback) | Qwen3.8-9B Q4 | 12288 / 1 | 12288 | f16 | applied, service disabled |
| Yoga Arc 140T | Qwen3.5-9B Q4 | 16384 / 1 | 16384 | f16 | applied, service disabled |

Worker IDs and pool slots are now: `host-35b` 1, `pc2-9b` 1, `pc3-35b` 1,
`pc4-9b` 1, `pc5-9b` 1, `pc6-9b` 1. The Linux users differ per machine
(`kyle`, `lucas`, `james`, `nicholas`, `jonathon`), which is why a single
`jonathon@` inventory reported false permission errors.

## Measured after the change

130-token prompt, 64 output tokens, temperature 0:

| Machine | Profile | Prefill | Decode |
| --- | --- | ---: | ---: |
| Host (earlier 2-slot profile) | 24576 / 2, f16 | 751 | 55.5 |
| Kyle (earlier 2-slot profile) | 24576 / 2, f16 | 208 | 28.0 |
| Lucas | 12288 / 1, f16 | 229 | 11.5 |
| Cygnus | 12288 / 1, f16 | 231 | 26.3 |
| Nicholas | 12288 / 1, f16 | 472 | 37.5 |
| Yoga | 16384 / 1, f16 | 88 | 11.5 |
| Taurus | Strata 16384 / 1 | — | ~42.6 (earlier) |

The worker agents were updated to match the served models:

```text
pc3-35b  Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS  2 slots  accepting true
pc4-9b   Qwen3.8-9B-Q4_K_M              1 slot   accepting true
pc5-9b   Qwen3.8-9B-Q4_K_M              1 slot   accepting true
```

All three were added to the host pool and each returned `READY` to a forced
dispatch test.

## KV quantization caveat

On the current Vulkan build, `-ctk q4_0 -ctv q4_0` and q8_0 caused
`Flash Attention over K/V rows not supported` and disabled Flash Attention for
the 35B host model. Prefill fell sharply. Keep f16 KV unless a load test shows
both a successful FA path and acceptable prefill.

Use KV quantization only after checking the startup log:

```text
Flash Attention over K/V rows ... not supported
```

If that line appears, remove the KV flags or reduce context instead.

## Launcher controls

`sirius-harness-llama-start` now reads these from `selected-model.json`:

```json
{
  "ctx_size": 12288,
  "parallel": 1,
  "kv_type": "f16",
  "kv_offload": true,
  "predict": 2048
}
```

Additional tunable keys: `n_cpu_moe`, `threads`, `flash_attn`.
`kv_offload: false` moves the whole KV cache to RAM. Vega and Lyra use this in
a temporary `session-profile.json` overlay for their 49,152-token long-chat
tier; see [Session memory profiles](llama-service.md#session-memory-profiles).
Environment fallbacks: `HARNESS_LLAMA_CTX`, `HARNESS_LLAMA_PARALLEL`,
`HARNESS_LLAMA_KV_TYPE`, `HARNESS_LLAMA_PREDICT`, `HARNESS_LLAMA_THREADS`,
`HARNESS_LLAMA_FLASH_ATTN`, `HARNESS_LLAMA_KV_OFFLOAD`.

`selected-model.json` wins over the environment. The systemd drop-in is still
useful for machines that have no per-model file yet.

## Deploying to an 8 GB worker

```bash
install -m755 ~/sirius-os-harness/apps/vega/assets/helpers/sirius-harness-llama-start \
  ~/.local/bin/sirius-harness-llama-start

python3 - <<'PY'
import json
p = "/home/USER/.config/sirius-harness/selected-model.json"
d = json.load(open(p))
d.update({"ctx_size": 12288, "parallel": 1, "predict": 2048})
d.pop("kv_type", None)
json.dump(d, open(p, "w"), indent=2)
PY

mkdir -p ~/.config/systemd/user/llama-server.service.d
cat > ~/.config/systemd/user/llama-server.service.d/40-fleet.conf <<'EOF'
[Service]
Environment=HARNESS_LLAMA_CTX=12288
Environment=HARNESS_LLAMA_PARALLEL=1
EOF
systemctl --user daemon-reload
systemctl --user restart llama-server
```

Then verify:

```bash
journalctl --user -u llama-server -n 80 | grep -E "n_ctx_slot|n_slots|Flash Attention"
curl -fsS http://127.0.0.1:8080/health
```

Expected: `n_slots = 1`, `n_ctx_slot = 12288`, no FA fallback warning, and a
normal decode/prefill benchmark.

## Deploying to a 16 GB machine

Same steps with:

```json
{"ctx_size": 24576, "parallel": 1, "predict": 2048}
```

and:

```text
HARNESS_LLAMA_CTX=24576
HARNESS_LLAMA_PARALLEL=1
```

Do not set a profile `context_limit` above the per-slot value. The governor
uses the smaller of the profile limit and the server's reported context.

## Verification

The host now reports 32768 with 1 slot (49152 CPU-KV while a long Vega or Lyra
chat is active). Earlier fleet verification reported Kyle 24576 with 1 slot,
Lucas/Nicholas 12288 with 1 slot, and Yoga 16384 with 1 slot. Taurus runs a
separate 35B endpoint on 8090 at 16384/1; its 9B llama service is inactive.

## Host worker agent

The host now runs `sirius-worker-agent.service` as user `host-35b` on
`0.0.0.0:8765` with two slots, model `Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS`, and
`model_service=llama-server.service`. It is enabled at login.

Its admission policy is the same as the other workers: it reports
`accepting: false` while the desktop user is active (`idle_seconds: 120`) and
turns accepting after the idle window. That is not a broken agent. The
`host-35b` pool entry follows the same state.
