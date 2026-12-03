# Altair provider configuration

Default profile: `deepseek-chat`.

## DeepSeek

1. Create an API key: https://platform.deepseek.com/api_keys
2. Add credit / top up: https://platform.deepseek.com/top_up
3. Add the key to your secrets file:

```bash
# ~/.config/local-harness/secrets.env, mode 600
DEEPSEEK_API_KEY=sk-...
```

## Kimi

1. Create an API key: https://platform.kimi.ai/console/api-keys
2. Top up the Kimi account: https://platform.kimi.ai/console/pay-detail
3. Add the key to the same secrets file:

```bash
MOONSHOT_API_KEY=sk-...
```

Kimi `kimi-k3` requires `temperature: 1`; the Altair profile already sets this.

## OpenAI / ChatGPT

1. Create an API key: https://platform.openai.com/api-keys
2. Add credit to the OpenAI account.
3. Add the key to the same secrets file:

```bash
OPENAI_API_KEY=sk-...
```

`CHATGPT_KEY=...` is also accepted as an alias.

Deneb profiles: `openai-gpt-4o` and `openai-gpt-4o-mini`.

## Apply keys

```bash
chmod 600 ~/.config/local-harness/secrets.env
systemctl --user restart altair.service
```

The Altair service reads keys through `EnvironmentFile`; never put keys in
`models.json`, profiles, Git, or chat.

## Profiles

```bash
cargo run -p altair -- --profile deepseek-reasoner serve
cargo run -p altair -- --profile kimi-k3 serve
cargo run -p altair -- --profile openai-gpt-4o serve
```

If the Kimi account has no balance, requests fail with:

```text
429 insufficient balance
```

Top up at the Kimi billing page, then restart/retry.
