# Fleet context profiles

The goal is a usable **per-slot** context, not the largest total `-c`. The
harness budget is:

```text
per_slot = ctx_size / parallel
prompt_budget = per_slot - max_tokens - safety
```

With `max_tokens = 2048` and the window-scaled safety reserve:

| per-slot | prompt budget |
| ---: | ---: |
| 8192 | ~5632 |
| 12288 | ~9472 |
| 16384 | ~13312 |

An 8k slot is too small for the agent system prompt plus a task. Use at least
12k per slot.

## Applied profiles

| Tier | Model | ctx / parallel | per-slot | KV | State |
| --- | --- | ---: | ---: | --- | --- |
| 16 GB host | Qwen4-35B IQ3 | 24576 / 2 | 12288 | f16 | applied |
| 8 GB Taurus (Strata) | Qwen4-35B IQ3 | 16384 / 1 | 16384 | offload | applied |
| 8 GB Taurus (llama fallback) | Qwen3.8-9B Q4 | 12288 / 1 | 12288 | f16 | applied, service disabled |
| Yoga Arc 140T | Qwen3.5-9B Q4 | 16384 / 1 | 16384 | f16 | applied, service disabled |

The 8 GB llama.cpp workers other than Taurus should use `12288 / 1` with
`Qwen3.8-9B`; the 16 GB machines use `24576 / 2` with the 35B.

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
  "predict": 2048
}
```

Environment fallbacks: `HARNESS_LLAMA_CTX`, `HARNESS_LLAMA_PARALLEL`,
`HARNESS_LLAMA_KV_TYPE`, `HARNESS_LLAMA_PREDICT`.

`selected-model.json` wins over the environment. The systemd drop-in is still
useful for machines that have no per-model file yet.

## Deploying to an 8 GB worker

```bash
install -m755 ~/sirius-os-harness/apps/vega-gtk/assets/helpers/sirius-harness-llama-start \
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
{"ctx_size": 24576, "parallel": 2, "predict": 2048}
```

and:

```text
HARNESS_LLAMA_CTX=24576
HARNESS_LLAMA_PARALLEL=2
```

Do not set a profile `context_limit` above the per-slot value. The governor
uses the smaller of the profile limit and the server's reported context.

## Pending

Kyle, Lucas, Nicholas and Cygnus currently reject the host SSH key
(`Permission denied (publickey)`). They still need this profile applied from a
console or after their authorized keys are restored. Until then the pool may
route to an old 8k-slot worker.
