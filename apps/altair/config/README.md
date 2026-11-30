# Altair provider configuration

Default profile: `deepseek-chat`.

```bash
export DEEPSEEK_API_KEY=...
export MOONSHOT_API_KEY=...
cargo run -p altair -- serve
```

Select another profile:

```bash
cargo run -p altair -- --profile deepseek-reasoner serve
cargo run -p altair -- --profile kimi-k3 serve
```

Keys are read from the environment or a mode-0600 secrets file. They are never
stored in the profile JSON.
