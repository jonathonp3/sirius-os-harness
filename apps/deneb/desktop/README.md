# Deneb Desktop

TypeScript/Electron shell for Deneb, the cross-desktop API client.

```bash
pnpm install
pnpm --dir apps/deneb/desktop build
pnpm --dir apps/deneb/desktop start
```

It starts the bundled Harness backend on port `8797` with a per-launch
token, waits for `/api/health`, and loads the Deneb UI in a native window.
The bundled UI is Deneb's and the backend is the shared `harness-desktop`
crate and executable.
The backend is packaged into the AppImage, so nothing has to be installed
separately.
