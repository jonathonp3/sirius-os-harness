# Models and providers

## Vega

Vega talks to a llama.cpp server:

```text
http://127.0.0.1:8080
```

The server and its models are host services, separate from the app itself.

### Model location

```text
~/.local/share/llama.cpp/models
```

### Selected model

```text
~/.config/sirius-harness/selected-model.json
```

### Switch or restart a model

The Models panel uses:

```text
~/.local/bin/sirius-harness-modelctl select <path>
```

That helper:

```text
writes selected-model.json
restarts llama-server
waits for /health
rolls back if the new model fails
```

Restart the service directly when needed:

```bash
systemctl --user restart llama-server
systemctl --user status llama-server
```

### Hugging Face

The Models panel supports:

```text
Search → Files → Download
```

Downloads use `sirius-harness-modelctl`, show progress, can be cancelled, and
verify the GGUF and available SHA-256 data. A downloaded model is not activated
automatically.

### Active model

The active card is blue and marked `ACTIVE`. The selected-model file is
authoritative; restarting the active model does not restart the GTK app. Model
cards show alias, size, quantization, and vision capability; the active card
also shows context and the projector path. Vocabulary files are not listed as
selectable models. **Details** opens a dedicated view with every shard, missing
shards, projector path/size/source, extra PLE shard, and the selected tuning.

### Troubleshooting a switch

```bash
~/.local/bin/sirius-harness-modelctl list
~/.local/bin/sirius-harness-modelctl select /path/to/model.gguf
journalctl --user -u llama-server -n 100 --no-pager
```

The GTK switch runs in a background thread and shows a dialog for the expected
wait and any error.

## Lyra

Lyra uses the same local llama.cpp server and model store as Vega:

```text
endpoint: http://127.0.0.1:8080
models:   ~/.local/share/llama.cpp/models
helper:   ~/.local/bin/sirius-harness-modelctl
```

Settings → **Models** lists installed GGUFs with alias, size, quantization,
and vision metadata. **Details** shows the full shard and projector inventory.
**Use model** switches llama-server immediately and restarts Lyra.

Settings → **Hugging Face** searches GGUF repositories, lists files, and installs
a selected file. Lyra has no API-key, secrets, or billing settings; remote
providers are hidden and only the local provider is shown.

## Deneb

Deneb uses remote APIs instead of llama.cpp.

### Providers

```text
DeepSeek
Kimi
```

Provider and model selection live in the Deneb desktop UI. API keys are
read from one canonical file shared by every app:

```text
~/.config/sirius-harness/secrets.env
```

Keep it mode `600`:

```bash
chmod 600 ~/.config/sirius-harness/secrets.env
```

The older per-app files (`~/.config/altair/secrets.env`,
`~/.config/deneb/secrets.env`) are still read as fallbacks, but a key in the
canonical file wins, so rotating a key is one edit instead of three. A file value
still beats an inherited shell variable.

Keys:

```text
DEEPSEEK_API_KEY=...
MOONSHOT_API_KEY=...
```

Deneb ignores inherited shell API key variables so the secrets file wins.

In Altair and Deneb, for a direct DeepSeek API connection, select the
`deepseek-flash-latest` profile. It sends the wire model ID `deepseek-flash` to
`https://api.deepseek.com`; the model served behind that ID is updated by
DeepSeek without an app release. New profiles without a saved selection use
this direct DeepSeek profile by default.
New profile names still arrive through an app update or the provider manager's
manual available-model discovery.

### 401 errors

`401 Authentication Fails` means the API key was rejected.

```bash
curl -H "Authorization: Bearer $DEEPSEEK_API_KEY" https://api.deepseek.com/models
```

Fix the key in `~/.config/sirius-harness/secrets.env`, then restart Deneb.

## Related

- [Installation](install.md)
- [Troubleshooting](troubleshooting.md)
