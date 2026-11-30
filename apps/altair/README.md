# Altair

DeepSeek and Kimi-first harness built on `harness-cli` and `harness-server`.

```text
apps/altair/ui/       Altair-owned UI bundle
ALTAIR_UI_DIR         optional UI override
DEEPSEEK_API_KEY      DeepSeek API key
MOONSHOT_API_KEY      Kimi/Moonshot API key
```

Run from source:

```bash
cargo run -p altair -- serve
```

The UI source is `apps/altair/ui`. Build it first:

```bash
cd apps/altair/ui
pnpm install
pnpm build
ALTAIR_UI_DIR=dist cargo run -p altair -- serve
```

Provider selection is stored under `~/.config/altair/`, not Local Harness. API
keys remain environment secrets.
