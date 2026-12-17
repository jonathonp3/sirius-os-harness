# Deneb provider configuration

Default profile: `deepseek-chat`.

## DeepSeek

1. Create an API key: https://platform.deepseek.com/api_keys
2. Add credit / top up: https://platform.deepseek.com/top_up
3. Add the key to your secrets file:

```bash
# ~/.config/sirius-harness/secrets.env, mode 600
DEEPSEEK_API_KEY=sk-...
```

## Kimi

1. Create an API key: https://platform.kimi.ai/console/api-keys
2. Top up the Kimi account: https://platform.kimi.ai/console/pay-detail
3. Add the key to the same secrets file:

```bash
MOONSHOT_API_KEY=sk-...
```

Kimi `kimi-k3` requires `temperature: 1`; the Deneb profile already sets this.

## OpenAI / ChatGPT

1. Create an API key: https://platform.openai.com/api-keys
2. Add credit to the OpenAI account.
3. Add the key to the same secrets file:

```bash
OPENAI_API_KEY=sk-...
```

`CHATGPT_KEY=...` is also accepted as an alias.

Deneb profiles: `openai-gpt-4o` and `openai-gpt-4o-mini`.

## OpenRouter

```bash
OPENROUTER_API_KEY=sk-or-...
```

Profile: `openrouter-auto`.

## Google Gemini

```bash
GEMINI_API_KEY=...
# GOOGLE_API_KEY is also accepted
```

Profiles: `gemini-2.5-pro` and `gemini-2.5-flash`.

## xAI Grok

```bash
XAI_API_KEY=...
# GROK_API_KEY is also accepted
```

Profile: `grok-4`.

## Custom OpenAI-compatible endpoint

Custom endpoints are opt-in and are not seeded by Deneb. Add one to
`models.json` in the app config directory:

```json
"my-endpoint": {
  "provider": "custom",
  "model": "my-model",
  "endpoint": "https://my-server.example/v1",
  "context_limit": 32768,
  "max_tokens": 4096,
  "tool_policy": "full",
  "api_key_env": "MY_API_KEY"
}
```

The key is optional. Supported servers include Ollama, LM Studio, vLLM,
llama.cpp server, LiteLLM, and LocalAI.

## Apply keys

```bash
chmod 600 ~/.config/sirius-harness/secrets.env
systemctl --user restart harness-desktop.service
```

The host service reads keys through `EnvironmentFile`; never put keys in
`models.json`, profiles, Git, or chat.

## Profiles

```bash
cargo run -p harness-desktop -- --profile deepseek-reasoner serve
cargo run -p harness-desktop -- --profile kimi-k3 serve
cargo run -p harness-desktop -- --profile openai-gpt-4o serve
```

If the Kimi account has no balance, requests fail with:

```text
429 insufficient balance
```

Top up at the Kimi billing page, then restart/retry.
