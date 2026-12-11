import { app, BrowserWindow, clipboard, dialog, ipcMain, Menu, shell } from "electron";
import { spawn, ChildProcess } from "node:child_process";
import { createServer as createNetServer } from "node:net";
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { homedir, tmpdir } from "node:os";
import { join, resolve, sep } from "node:path";
import { spawn as spawnProcess } from "node:child_process";

let PORT = 8797;
const TOKEN = [...crypto.getRandomValues(new Uint8Array(16))]
  .map((value) => value.toString(16).padStart(2, "0"))
  .join("");
app.disableHardwareAcceleration();

const HOME = homedir();
const LEGACY_CONFIG = join(HOME, ".config", "altair");
const CONFIG = join(HOME, ".config", "deneb");
if (!existsSync(CONFIG) && existsSync(LEGACY_CONFIG)) {
  try {
    cpSync(LEGACY_CONFIG, CONFIG, { recursive: true });
  } catch (error) {
    console.error(`Deneb config migration failed: ${String(error)}`);
  }
}
app.setPath("userData", CONFIG);
const SECRETS = join(CONFIG, "secrets.env");
const RESOURCES = process.resourcesPath;
const BUNDLED_BACKEND = join(RESOURCES, "backend", "altair");
const BUNDLED_UI = join(RESOURCES, "ui");
const BUNDLED_MODELS = join(RESOURCES, "models.json");
const REGISTRY = join(CONFIG, "models.json");
let server: ChildProcess | null = null;
let mainWindow: BrowserWindow | null = null;

function health(): Promise<boolean> {
  return fetch(`http://127.0.0.1:${PORT}/api/health`, { signal: AbortSignal.timeout(300) })
    .then((response) => response.ok)
    .catch(() => false);
}

async function probePort(port: number): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = createNetServer();
    probe.once("error", reject);
    probe.listen(port, "127.0.0.1", () => {
      const address = probe.address();
      const found = typeof address === "object" && address ? address.port : port;
      probe.close(() => resolve(found));
    });
  });
}

async function choosePort(): Promise<number> {
  try {
    // A stable origin keeps localStorage preferences (theme, scale, etc.).
    return await probePort(8797);
  } catch {
    return await probePort(0);
  }
}

async function waitForServer(): Promise<boolean> {
  for (let i = 0; i < 80; i++) {
    if (await health()) return true;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  return false;
}

async function startServer(): Promise<void> {
  mkdirSync(CONFIG, { recursive: true });
  if (!existsSync(REGISTRY)) {
    const seed = existsSync(BUNDLED_MODELS) ? BUNDLED_MODELS : join(LEGACY_CONFIG, "models.json");
    if (existsSync(seed)) {
      try { cpSync(seed, REGISTRY); } catch (error) { console.error(`Deneb registry seed failed: ${String(error)}`); }
    }
  }
  if (!existsSync(SECRETS)) {
    writeFileSync(SECRETS, "", { mode: 0o600 });
  }

  let mcpPath = join(CONFIG, "mcp.json");
  if (!existsSync(mcpPath)) {
    writeFileSync(mcpPath, "{\"servers\":[]}\n", { mode: 0o600 });
  }
  if (process.env.FLATPAK_ID) {
    try {
      const raw = JSON.parse(readFileSync(mcpPath, "utf8")) as { servers?: { command?: string; args?: string[] }[] };
      const servers = (raw.servers ?? []).map((server) => {
        if (!server.command || server.command === "/usr/bin/flatpak-spawn") return server;
        return { ...server, command: "/usr/bin/flatpak-spawn", args: ["--host", server.command, ...(server.args ?? [])] };
      });
      mcpPath = join(CONFIG, "mcp-flatpak.json");
      writeFileSync(mcpPath, JSON.stringify({ servers }, null, 2) + "\n", { mode: 0o600 });
    } catch {}
  }
  const env: NodeJS.ProcessEnv = { ...process.env };
  delete env.DEEPSEEK_API_KEY;
  delete env.MOONSHOT_API_KEY;
  delete env.OPENAI_API_KEY;
  Object.assign(env, {
    ALTAIR_UI_DIR: existsSync(BUNDLED_UI) ? BUNDLED_UI : "/app/deneb/resources/ui",
    HARNESS_REGISTRY: REGISTRY,
    HARNESS_PROVIDER_DIR: CONFIG,
    HARNESS_SECRETS: join(CONFIG, "secrets.env"),
    HARNESS_PROFILE_FILE: join(CONFIG, "profile"),
    HARNESS_MCP: mcpPath,
    HARNESS_APP_PROFILE: "deneb",
    HARNESS_HIDE_LOCAL_PROVIDER: "1",
    HARNESS_HIDE_REMOTE_PROVIDERS: "0",
  });

  if (existsSync(BUNDLED_BACKEND)) {
    server = spawn(BUNDLED_BACKEND, [
      "--workspace", HOME,
      "serve", "--port", String(PORT), "--token", TOKEN,
    ], { env, stdio: ["ignore", "pipe", "pipe"] });
  } else {
    const args = [
      "run", "--command=altair",
      "--env=ALTAIR_UI_DIR=/app/deneb/resources/ui",
      `--env=HARNESS_REGISTRY=${REGISTRY}`,
      `--env=HARNESS_PROVIDER_DIR=${CONFIG}`,
      `--env=HARNESS_SECRETS=${CONFIG}/secrets.env`,
      `--env=HARNESS_PROFILE_FILE=${CONFIG}/profile`,
      `--env=HARNESS_MCP=${CONFIG}/mcp.json`,
      "--env=HARNESS_HIDE_LOCAL_PROVIDER=1",
      // Forward the step limit into the sandbox; flatpak run does not inherit
      // the caller's environment.
      ...(process.env.HARNESS_MAX_STEPS
        ? [`--env=HARNESS_MAX_STEPS=${process.env.HARNESS_MAX_STEPS}`]
        : []),
      "org.siriusos.Altair",
      "--workspace", HOME,
      "serve", "--port", String(PORT), "--token", TOKEN,
    ];
    server = spawn("flatpak", args, { stdio: ["ignore", "pipe", "pipe"] });
  }
  server.stderr?.on("data", (chunk) => process.stderr.write(chunk));
  server.on("exit", (code) => {
    if (code && code !== 0) process.stderr.write(`altair backend exited: ${code}\n`);
  });
}

async function createWindow(): Promise<void> {
  PORT = await choosePort();
  await startServer();
  const ready = await waitForServer();
  const window = new BrowserWindow({
    width: 1280,
    height: 860,
    minWidth: 860,
    minHeight: 600,
    title: "Deneb",
    backgroundColor: "#0b0d10",
    autoHideMenuBar: true,
    webPreferences: { preload: join(__dirname, "preload.js"), sandbox: true, contextIsolation: true },
  });
  if (!ready) {
    await window.loadURL("data:text/html,<h1>Deneb backend did not start</h1><p>Install the org.siriusos.Altair Flatpak backend first.</p>");
    dialog.showErrorBox("Deneb backend failed", "The Altair Flatpak backend did not become healthy.");
    return;
  }
  window.webContents.session.on("will-download", (event, item) => {
    event.preventDefault();
    void dialog.showSaveDialog(window, { defaultPath: item.getFilename() }).then((result) => {
      if (!result.canceled && result.filePath) {
        item.setSavePath(result.filePath);
      }
    });
  });
  // A link in a chat reply must never navigate this window: the app is a
  // single-page shell, so following it would replace the UI and lose the
  // session. Hand http(s) links to the system browser and refuse the rest.
  window.webContents.setWindowOpenHandler(({ url }) => {
    if (/^https?:\/\//i.test(url)) void shell.openExternal(url);
    return { action: "deny" };
  });
  window.webContents.on("will-navigate", (event, url) => {
    // The shell loads from the local backend; anything else is a stray link.
    if (url.startsWith(`http://127.0.0.1:${PORT}/`)) return;
    event.preventDefault();
    if (/^https?:\/\//i.test(url)) { void shell.openExternal(url); return; }
    // A file:// link is a local path the agent handed the user; open it with
    // the default application when it resolves inside the allowed roots.
    const local = resolveFileUrl(url);
    if (local) void shell.openPath(local);
  });
  window.webContents.session.setSpellCheckerLanguages(["en-AU"]);
  window.webContents.session.setSpellCheckerEnabled(true);
  window.webContents.on("context-menu", (_event, params) => {
    // A right-click on a file row or an image is handled by the renderer,
    // which opens the file menu. Electron also fires this event for the same
    // gesture, and its menu would replace the file menu, so skip it when the
    // click was not inside an editable field.
    //
    // The exception is a selection: right-clicking selected chat text must
    // offer Copy. The chat view is read-only, so `isEditable` is false there,
    // which is why Copy used to be missing from every reply.
    const hasSelection = (params.selectionText ?? "").trim().length > 0;
    if (!params.isEditable && !params.misspelledWord && !hasSelection) return;
    const template: Electron.MenuItemConstructorOptions[] = [];
    if (params.misspelledWord) {
      for (const suggestion of params.dictionarySuggestions.slice(0, 6)) {
        template.push({ label: suggestion, click: () => window.webContents.replaceMisspelling(suggestion) });
      }
      if (params.dictionarySuggestions.length === 0) template.push({ label: "No spelling suggestions", enabled: false });
      template.push({ type: "separator" });
    }
    if (params.isEditable) {
      template.push(
        { role: "cut", enabled: params.editFlags.canCut },
        { role: "copy", enabled: params.editFlags.canCopy },
        { role: "paste", enabled: params.editFlags.canPaste },
      );
    } else {
      // Read-only text: copying the selection is the only useful action.
      template.push({ role: "copy", enabled: hasSelection });
    }
    template.push({ type: "separator" }, { role: "selectAll" });
    Menu.buildFromTemplate(template).popup({ window });
  });
  mainWindow = window;
  await window.loadURL(`http://127.0.0.1:${PORT}/?token=${TOKEN}`);
}

async function restartBackend(): Promise<void> {
  server?.kill("SIGTERM");
  server = null;
  await new Promise((resolve) => setTimeout(resolve, 500));
  await startServer();
  const ready = await waitForServer();
  if (!ready) throw new Error("Altair backend did not restart");
  await mainWindow?.loadURL(`http://127.0.0.1:${PORT}/?token=${TOKEN}`);
}

ipcMain.handle("altair:restart", async () => {
  await restartBackend();
  return true;
});

async function checkForUpdates(): Promise<{ updated: boolean; message: string }> {
  if (!process.env.APPIMAGE) return { updated: false, message: "Self-update is available in the AppImage build." };
  const response = await fetch("https://api.github.com/repos/jonathonp3/sirius-os-harness/releases/latest", {
    headers: { "User-Agent": "Deneb-Electron" },
  });
  if (!response.ok) return { updated: false, message: `Update check failed: HTTP ${response.status}` };
  const release = await response.json() as { assets?: { name: string; browser_download_url: string }[] };
  const asset = release.assets?.find((item) => /^Deneb-.*\.AppImage$/.test(item.name));
  if (!asset) return { updated: false, message: "No AppImage asset found." };
  const version = asset.name.match(/Deneb-(.+)\.AppImage/)?.[1];
  if (!version || version === app.getVersion()) return { updated: false, message: `Deneb ${app.getVersion()} is up to date.` };
  const download = await fetch(asset.browser_download_url);
  if (!download.ok) return { updated: false, message: `Download failed: HTTP ${download.status}` };
  const target = process.env.APPIMAGE;
  const temp = `${target}.new`;
  const old = `${target}.old`;
  writeFileSync(temp, Buffer.from(await download.arrayBuffer()));
  chmodSync(temp, 0o755);
  renameSync(target, old);
  renameSync(temp, target);
  spawnProcess(target, [], { detached: true, stdio: "ignore" }).unref();
  app.quit();
  return { updated: true, message: `Updated to ${version}; relaunching…` };
}

ipcMain.handle("altair:update", checkForUpdates);

/// Identity for the About section. The renderer is sandboxed and has no access
/// to the package manifest, so the version and app id come from the main
/// process, which is the only place that knows them.
ipcMain.handle("altair:app-info", () => ({
  name: app.getName(),
  version: app.getVersion(),
  appId: "org.siriusos.Deneb.Electron",
  electron: process.versions.electron,
  chrome: process.versions.chrome,
}));

/// Resolve a `file://` URL to a path the app is willing to open.
///
/// Only files under the home directory or the temp directory are allowed, the
/// same rule the path chips use. A `file://` link is otherwise a way to hand
/// an arbitrary local path to the OS handler, so this check is what keeps a
/// crafted link in model output from launching something unexpected.
function resolveFileUrl(url: string): string | null {
  if (!/^file:\/\//i.test(url)) return null;
  let path: string;
  try {
    path = fileURLToPath(url);
  } catch {
    return null;
  }
  const resolved = resolve(path);
  const allowed = [resolve(HOME), resolve(tmpdir())];
  const inside = allowed.some((root) => resolved === root || resolved.startsWith(root + sep));
  if (!inside) return null;
  // Being under $HOME is not enough: a traversal like ~/Pictures/../.ssh/id_rsa
  // still lands inside home. Refuse any path through a hidden directory so a
  // link cannot reach credentials or config.
  const relative = resolved.startsWith(resolve(HOME) + sep)
    ? resolved.slice(resolve(HOME).length + 1)
    : "";
  if (relative.split(sep).some((part) => part.startsWith("."))) return null;
  return resolved;
}


/// Directory holding this app's custom CSS themes.
function themesDir(): string {
  // `CONFIG` is ~/.config/deneb, which is where the app keeps its settings.
  // This used to point at the legacy altair directory, so a theme dropped in
  // ~/.config/deneb/themes was never found.
  return join(CONFIG, "themes");
}

/// List the custom themes on disk, newest name order, so the renderer can
/// offer them in the Appearance dropdown without knowing the path.
ipcMain.handle("altair:list-themes", async () => {
  const dir = themesDir();
  try {
    const entries = await readdir(dir, { withFileTypes: true });
    return entries
      .filter((entry) => entry.isFile() && entry.name.endsWith(".css"))
      .map((entry) => ({
        id: entry.name.replace(/\.css$/, ""),
        name: entry.name.replace(/\.css$/, "").replace(/[-_]/g, " "),
        path: join(dir, entry.name),
      }))
      .sort((a, b) => a.name.localeCompare(b.name));
  } catch {
    // A missing directory just means no custom themes yet.
    return [];
  }
});

/// Read one theme's CSS. The renderer injects it into a <style> tag.
ipcMain.handle("altair:read-theme", async (_event, id: unknown) => {
  if (typeof id !== "string" || !/^[A-Za-z0-9._-]+$/.test(id)) {
    return { ok: false, error: "invalid theme id" };
  }
  try {
    const css = await readFile(join(themesDir(), `${id}.css`), "utf8");
    return { ok: true, css };
  } catch (error) {
    return { ok: false, error: String(error) };
  }
});

/// Open a URL in the system browser. Restricted to http(s) so a crafted link
/// cannot launch an arbitrary handler.
ipcMain.handle("altair:open-external", async (_event, url: unknown) => {
  if (typeof url !== "string") return { ok: false, error: "invalid url" };
  if (/^https?:\/\//i.test(url)) {
    await shell.openExternal(url);
    return { ok: true };
  }
  // A local file opens with the default application. The path is validated
  // first so a crafted link cannot reach outside the home or temp directory.
  const local = resolveFileUrl(url);
  if (!local) return { ok: false, error: "only http(s) and local file links can be opened" };
  const failure = await shell.openPath(local);
  return failure ? { ok: false, error: failure } : { ok: true };
});

ipcMain.handle("altair:file-menu", (event, path: string) => {
  const window = BrowserWindow.fromWebContents(event.sender) ?? undefined;
  Menu.buildFromTemplate([
    { label: "Show in file manager", click: () => shell.showItemInFolder(path) },
    { label: "Copy path", click: () => clipboard.writeText(path) },
  ]).popup({ window });
});

const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
} else {
  app.on("second-instance", () => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.focus();
    }
  });
  app.whenReady().then(() => {
    createWindow().catch((error) => {
      dialog.showErrorBox("Altair failed to start", String(error));
      app.quit();
    });
    app.on("activate", () => {
      if (BrowserWindow.getAllWindows().length === 0) void createWindow();
    });
  });
}

app.on("window-all-closed", () => {
  server?.kill("SIGTERM");
  server = null;
  app.quit();
});

app.on("before-quit", () => {
  server?.kill("SIGTERM");
  server = null;
});
