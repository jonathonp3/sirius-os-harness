# Altair Desktop

Native TypeScript/Electron shell around the installed `org.siriusos.Altair` Flatpak.

```bash
pnpm install
pnpm --dir apps/altair/desktop build
pnpm --dir apps/altair/desktop start
```

It starts the Flatpak backend on port `8797` with a per-launch token,
waits for `/api/health`, and loads the Altair UI in a native window.

The shell is not a replacement for the Flatpak: it currently requires
`org.siriusos.Altair` to be installed.
