# Altair Desktop

TypeScript/Electron shell for Deneb, the cross-desktop API client.

```bash
pnpm install
pnpm --dir apps/altair/desktop build
pnpm --dir apps/altair/desktop start
```

It starts the bundled Harness backend on port `8797` with a per-launch
token, waits for `/api/health`, and loads the Altair UI in a native window.
The backend is packaged into the AppImage, so nothing has to be installed
separately.
