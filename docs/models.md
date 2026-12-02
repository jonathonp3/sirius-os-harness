# Models and providers

## Local Harness GTK

Local Harness GTK talks to a llama.cpp server:

```text
http://127.0.0.1:8080
```

The server and its models are host services, not part of the Flatpak sandbox.

### Model location

```text
~/.local/share/llama.cpp/models
```

### Selected model

```text
~/.config/local-harness/selected-model.json
```

### Switch or restart a model

The Models panel uses:

```text
~/.local/bin/local-harness-modelctl select <path>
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

Downloads use `local-harness-modelctl`, show progress, can be cancelled, and
verify the GGUF and available SHA-256 data. A downloaded model is not activated
automatically.

### Active model

The active card is blue and marked `ACTIVE`. The selected-model file is
authoritative; restarting the active model does not restart the GTK app.

### Troubleshooting a switch

```bash
~/.local/bin/local-harness-modelctl list
~/.local/bin/local-harness-modelctl select /path/to/model.gguf
journalctl --user -u llama-server -n 100 --no-pager
```

The GTK switch runs in a background thread and shows a dialog for the expected
wait and any error.

## Altair Native

Altair uses remote APIs instead of llama.cpp.

### Providers

```text
DeepSeek
Kimi
```

Provider and model selection live in the Altair desktop UI. API keys are read
from the Altair secrets file:

```text
~/.config/altair/secrets.env
```

Keep it mode `600`:

```bash
chmod 600 ~/.config/altair/secrets.env
```

Keys:

```text
DEEPSEEK_API_KEY=...
MOONSHOT_API_KEY=...
```

Altair ignores inherited shell API key variables so the secrets file wins.

### 401 errors

`401 Authentication Fails` means the API key was rejected.

```bash
curl -H "Authorization: Bearer $DEEPSEEK_API_KEY" https://api.deepseek.com/models
```

Fix the key in `~/.config/altair/secrets.env`, then restart Altair.

## Related

- [Installation](install.md)
- [Troubleshooting](troubleshooting.md)
