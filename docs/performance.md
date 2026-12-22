# Performance and model comparison

## Performance dashboard

Open **Performance** from Vega's header, Lyra's top bar, or the command
palette.

The dashboard shows:

- current service health and active model;
- the latest cold/warm prefill and decode rates;
- recent benchmark runs with model, context, slots, GPU layers, and timestamp;
- the latest tune result and recent tune rounds.

**Run benchmark** runs `sirius-harness-modelctl bench` against the active local
model. It needs llama-server to be healthy and no chat to be running. The token
budget is clamped to 16–1024.

CLI equivalents:

```bash
~/.local/bin/sirius-harness-modelctl bench --tokens 128 --json
~/.local/bin/sirius-harness-modelctl tune
~/.local/bin/sirius-harness-modelctl history
```

The helper stores benchmark and tune records under
`~/.local/share/sirius-harness/llama-health.jsonl` and `llama-tune.jsonl`.

## Side-by-side model comparison

Open **Compare models** from Vega's header or **Compare** from Lyra's top bar.
Pick two installed local models, enter a shared prompt, and run the
comparison.

The local llama.cpp server serves one model at a time, so the comparison:

1. saves the exact `selected-model.json`;
2. selects the first model, waits for health, and runs the prompt directly
   against the local endpoint;
3. selects the second model and does the same;
4. restores the original selection file and restarts the original model.

Both responses and their prompt/completion token counts and wall time are shown
side by side. The original selection—including tuning overrides—is restored at
the end. Comparisons require two different models and no running chat.

Examples of the underlying selection/health flow:

```bash
~/.local/bin/sirius-harness-modelctl select /path/to/model-a.gguf
~/.local/bin/sirius-harness-modelctl select /path/to/model-b.gguf
```
