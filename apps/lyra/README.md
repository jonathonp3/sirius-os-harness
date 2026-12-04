# Lyra Electron

Lyra Electron is the local-model Electron app. It keeps Deneb Electron's
interface and switches the harness to the local llama.cpp provider:

```text
provider: local
endpoint: http://127.0.0.1:8080
remote providers: hidden
app profile: vega
```

The local llama.cpp server must already be running. Vega's `local-harness`
service and model switcher use the same endpoint and model store.

## Build

Build the shared backend once:

```bash
cargo build --release -p altair
```

Then:

```bash
pnpm install
pnpm --filter @sirius/lyra-ui build
cd apps/lyra/desktop
npm install
npm run dist
```

The AppImage is written to `apps/lyra/desktop/release/Lyra-0.1.0.AppImage`.

## Configuration

Lyra stores its own settings in `~/.config/lyra`. Its bundled registry is
`apps/lyra/config/models.json`; the default profile is `local-qwen`.
