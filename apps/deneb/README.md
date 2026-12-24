# Deneb

Deneb is the Electron API client for DeepSeek, Kimi, and OpenAI ChatGPT.

The Rust crate in this directory is `harness-desktop`, the shared desktop
backend used by Deneb and Lyra. The Electron packages and the standalone host
service use the `harness-desktop` binary.

```text
apps/deneb/desktop/   Electron shell and AppImage packaging
apps/deneb/ui/        Deneb-owned UI bundle
apps/deneb/config/    provider registry seed
apps/deneb/packaging/ standalone host service packaging
```

Build the shared backend:

```bash
cargo build --release -p harness-desktop
```

Build the UI:

```bash
pnpm install
pnpm --filter @sirius/deneb-ui build
```

Run the desktop shell from source:

```bash
pnpm --dir apps/deneb/desktop build
pnpm --dir apps/deneb/desktop start
```

One-shot headless runs use the same backend:

```bash
./target/release/harness-desktop headless --json "Run the tests and fix failures"
```

See [Headless runs](../../docs/headless.md).

Deneb stores its settings under `~/.config/deneb`. API keys stay in the shared
secrets file or the environment; they are not written to `models.json`.
