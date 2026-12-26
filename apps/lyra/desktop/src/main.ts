import { app, BrowserWindow, clipboard, dialog, ipcMain, Menu, shell } from "electron";
import { spawn, ChildProcess } from "node:child_process";
import { createServer as createNetServer } from "node:net";
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { homedir, tmpdir } from "node:os";
import { join, resolve, sep } from "node:path";
import { spawn as spawnProcess } from "node:child_process";

let PORT = 8798;
const TOKEN = [...crypto.getRandomValues(new Uint8Array(16))]
  .map((value) => value.toString(16).padStart(2, "0"))
  .join("");
app.disableHardwareAcceleration();
app.setName("org.siriusos.Lyra");

const HOME = homedir();
const CONFIG = process.env.XDG_CONFIG_HOME ? join(process.env.XDG_CONFIG_HOME, "lyra") : join(HOME, ".config", "lyra");
const LYRA_MCP = join(CONFIG, "mcp.json");
app.setPath("userData", CONFIG);
const USER_MODELS = join(CONFIG, "models.json");
const RESOURCES = process.resourcesPath;
const BUNDLED_BACKEND = join(RESOURCES, "backend", "harness-desktop");
const BUNDLED_UI = join(RESOURCES, "ui");
const BUNDLED_MODELS = join(RESOURCES, "models.json");
const INSTALLED_MODELCTL = join(HOME, ".local/bin/sirius-harness-modelctl");
const BUNDLED_MODELCTL = join(RESOURCES, "helpers", "sirius-harness-modelctl");
let server: ChildProcess | null = null;
let mainWindow: BrowserWindow | null = null;

type TunableValues = {
  max_tokens?: number | null;
  max_steps?: number | null;
  temperature?: number | null;
  max_children?: number | null;
  max_depth?: number | null;
};

const TUNABLES_PATH = join(process.env.XDG_CONFIG_HOME ?? join(HOME, ".config"), "sirius-harness", "tunables.json");

function readTunablesFile(): Record<string, TunableValues> {
  try {
    const parsed = JSON.parse(readFileSync(TUNABLES_PATH, "utf8"));
    return parsed && typeof parsed === "object" ? parsed as Record<string, TunableValues> : {};
  } catch {
    return {};
  }
}

function readTunables(): TunableValues {
  const value = readTunablesFile().lyra;
  return value && typeof value === "object" ? value : {};
}

function writeTunables(value: TunableValues): void {
  const all = readTunablesFile();
  const clean: TunableValues = {};
  for (const key of ["max_tokens", "max_steps", "temperature", "max_children", "max_depth"] as const) {
    const entry = value[key];
    if (typeof entry === "number" && Number.isFinite(entry)) clean[key] = entry;
  }
  if (Object.keys(clean).length) all.lyra = clean;
  else delete all.lyra;
  mkdirSync(join(TUNABLES_PATH, ".."), { recursive: true });
  const temp = `${TUNABLES_PATH}.tmp`;
  writeFileSync(temp, JSON.stringify(all, null, 2) + "\n");
  renameSync(temp, TUNABLES_PATH);
}

function applyTunables(env: NodeJS.ProcessEnv): void {
  const value = readTunables();
  if (typeof value.max_tokens === "number") env.HARNESS_MAX_TOKENS = String(value.max_tokens);
  if (typeof value.max_steps === "number") env.HARNESS_MAX_STEPS = String(value.max_steps);
  if (typeof value.temperature === "number") env.HARNESS_TEMPERATURE = String(value.temperature);
  if (typeof value.max_children === "number") env.HARNESS_MAX_CHILDREN = String(value.max_children);
  if (typeof value.max_depth === "number") env.HARNESS_MAX_DEPTH = String(value.max_depth);
}

/**
 * Hold or drop the model-service lease. A fresh install may have no helpers in
 * ~/.local/bin, and spawning a missing binary emits an unhandled "error" event,
 * which Electron reports as a main-process JavaScript error. Fall back to the
 * bundled helper, and swallow spawn errors: the backend still serves without a
 * lease, it just cannot stop a model service it never started.
 */
function lease(action: "acquire" | "release"): void {
  const helper = existsSync(INSTALLED_MODELCTL) ? INSTALLED_MODELCTL
    : existsSync(BUNDLED_MODELCTL) ? BUNDLED_MODELCTL
    : null;
  if (!helper) return;
  const child = spawn(helper, [action, "--pid", String(process.pid)], { stdio: "ignore", detached: true });
  child.on("error", () => {});
  child.unref();
}

function clearOwnedMemoryProfile(): boolean {
  const pid = server?.pid;
  if (!pid) return false;
  const profilePath = join(
    process.env.XDG_CONFIG_HOME ?? join(HOME, ".config"),
    "sirius-harness",
    "session-profile.json",
  );
  try {
    const profile = JSON.parse(readFileSync(profilePath, "utf8")) as { pid?: number };
    if (profile.pid === pid) {
      unlinkSync(profilePath);
      return true;
    }
  } catch {
    // No temporary profile exists.
  }
  return false;
}

function restartModelServer(): Promise<void> {
  const helper = existsSync(INSTALLED_MODELCTL) ? INSTALLED_MODELCTL
    : existsSync(BUNDLED_MODELCTL) ? BUNDLED_MODELCTL
    : null;
  if (!helper) return Promise.resolve();
  return new Promise((resolve) => {
    const child = spawn(helper, ["restart"], { stdio: "ignore" });
    child.on("error", () => resolve());
    child.on("close", () => resolve());
  });
}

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
    return await probePort(8798);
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
  const profilePath = join(CONFIG, "profile");
  if (!existsSync(profilePath) || readFileSync(profilePath, "utf8").trim() === "") {
    writeFileSync(profilePath, "local-qwen\n", { mode: 0o600 });
  }

  const mcpPath = LYRA_MCP;
  if (!existsSync(mcpPath)) {
    writeFileSync(mcpPath, "{\"servers\":[]}\n", { mode: 0o600 });
  }
  const env: NodeJS.ProcessEnv = { ...process.env };
  delete env.DEEPSEEK_API_KEY;
  delete env.MOONSHOT_API_KEY;
  delete env.OPENAI_API_KEY;
  Object.assign(env, {
    HARNESS_UI_DIR: BUNDLED_UI,
    HARNESS_REGISTRY: existsSync(USER_MODELS) ? USER_MODELS : BUNDLED_MODELS,
    HARNESS_PROVIDER_DIR: CONFIG,
    HARNESS_PROFILE_FILE: profilePath,
    HARNESS_MCP: mcpPath,
    HARNESS_MCP_CONFIG: LYRA_MCP,
    HARNESS_APP_PROFILE: "vega",
    HARNESS_HIDE_LOCAL_PROVIDER: "0",
    HARNESS_HIDE_REMOTE_PROVIDERS: "1",
  });

  applyTunables(env);
  if (!existsSync(BUNDLED_BACKEND)) {
    throw new Error(`The bundled Harness backend is missing: ${BUNDLED_BACKEND}`);
  }
  server = spawn(BUNDLED_BACKEND, [
    "--workspace", HOME,
    "serve", "--port", String(PORT), "--token", TOKEN,
  ], { env, stdio: ["ignore", "pipe", "pipe"] });
  server.stderr?.on("data", (chunk) => process.stderr.write(chunk));
  server.on("exit", (code) => {
    if (code && code !== 0) process.stderr.write(`Lyra backend exited: ${code}\n`);
  });
}

async function createWindow(): Promise<void> {
  PORT = await choosePort();
  const skillUpdate = await checkSkillUpdates();
  await startServer();
  const ready = await waitForServer();
  const window = new BrowserWindow({
    width: 1280,
    height: 860,
    minWidth: 860,
    minHeight: 600,
    title: "Lyra",
    backgroundColor: "#0b0d10",
    autoHideMenuBar: true,
    skipTaskbar: false,
    webPreferences: { preload: join(__dirname, "preload.js"), sandbox: true, contextIsolation: true },
  });
  if (!ready) {
    await window.loadURL("data:text/html,<h1>Lyra backend did not start</h1><p>The bundled local backend did not become healthy.</p>");
    dialog.showErrorBox("Lyra backend failed", "The local backend did not become healthy.");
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
  if (skillUpdate?.updated) {
    const updatedSkills = JSON.stringify(skillUpdate.managedSkills ?? skillUpdate.skills ?? []);
    const updatedPlugins = JSON.stringify(skillUpdate.managedPlugins ?? skillUpdate.plugins ?? []);
    await window.webContents.executeJavaScript(`(() => {
      const drop = (key, names) => {
        try {
          const current = JSON.parse(localStorage.getItem(key) || "[]");
          if (Array.isArray(current)) localStorage.setItem(key, JSON.stringify(current.filter((name) => !names.includes(name))));
        } catch {}
      };
      drop("altair-disabled-skills", ${updatedSkills});
      drop("altair-disabled-plugins", ${updatedPlugins});
    })()`, true).catch(() => {});
    void dialog.showMessageBox(window, {
      type: "info",
      title: "Plugins and skills updated",
      message: skillUpdate.message,
    });
  }
}

type SkillUpdate = {
  updated: boolean;
  message: string;
  skills?: string[];
  plugins?: string[];
  managedSkills?: string[];
  managedPlugins?: string[];
};

function checkSkillUpdates(): Promise<SkillUpdate | null> {
  if (!existsSync(BUNDLED_BACKEND)) return Promise.resolve(null);
  return new Promise((resolve) => {
    const child = spawn(BUNDLED_BACKEND, ["--update"], {
      env: { ...process.env, HARNESS_MCP_CONFIG: LYRA_MCP },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout?.on("data", (chunk) => { stdout += String(chunk); });
    child.stderr?.on("data", (chunk) => { stderr += String(chunk); });
    child.on("error", () => resolve(null));
    child.on("close", (code) => {
      if (code !== 0) {
        if (stderr.trim()) process.stderr.write(stderr);
        resolve(null);
        return;
      }
      try {
        const line = stdout.trim().split("\n").reverse().find((item) => item.trim().startsWith("{"));
        const report = line ? JSON.parse(line) as {
          version?: string;
          plugins?: string[];
          skills?: string[];
          managed_plugins?: string[];
          managed_skills?: string[];
          errors?: string[];
        } : {};
        const plugins = report.plugins ?? [];
        const skills = report.skills ?? [];
        const errors = report.errors ?? [];
        const parts: string[] = [];
        if (plugins.length) parts.push(`Plugins updated: ${plugins.join(", ")}`);
        if (skills.length) parts.push(`Skills updated: ${skills.join(", ")}`);
        if (errors.length) parts.push(`Some updates failed: ${errors.join("; ")}`);
        resolve({
          updated: plugins.length > 0 || skills.length > 0,
          message: parts.join("\n\n") || "Plugins and skills are already up to date.",
          skills,
          plugins,
          managedSkills: report.managed_skills ?? skills,
          managedPlugins: report.managed_plugins ?? plugins,
        });
      } catch {
        resolve(null);
      }
    });
  });
}

async function restartBackend(): Promise<void> {
  const hadProfile = clearOwnedMemoryProfile();
  if (hadProfile) await restartModelServer();
  server?.kill("SIGTERM");
  server = null;
  await new Promise((resolve) => setTimeout(resolve, 500));
  await startServer();
  const ready = await waitForServer();
  if (!ready) throw new Error("Lyra backend did not restart");
  await mainWindow?.loadURL(`http://127.0.0.1:${PORT}/?token=${TOKEN}`);
}

ipcMain.handle("altair:get-tunables", () => readTunables());

ipcMain.handle("altair:save-tunables", async (_event, value: unknown) => {
  if (!value || typeof value !== "object") throw new Error("invalid tunables");
  writeTunables(value as TunableValues);
  await restartBackend();
  return readTunables();
});

ipcMain.handle("altair:restart", async () => {
  await restartBackend();
  return true;
});

async function saveModel(model: string): Promise<{ saved: string }> {
  const raw = JSON.parse(readFileSync(BUNDLED_MODELS, "utf8")) as {
    default?: string
    models?: Record<string, { provider?: string; model?: string; endpoint?: string; [key: string]: unknown }>
  };
  const profile = raw.models?.[raw.default ?? "local-qwen"] ?? Object.values(raw.models ?? {})[0];
  if (!profile) throw new Error("Lyra's local model registry is missing");
  const next = {
    ...raw,
    models: {
      ...raw.models,
      [raw.default ?? "local-qwen"]: { ...profile, provider: "local", model },
    },
  };
  mkdirSync(CONFIG, { recursive: true });
  writeFileSync(USER_MODELS, JSON.stringify(next, null, 2) + "\n", { mode: 0o600 });
  await restartBackend();
  return { saved: model };
}

ipcMain.handle("altair:save-model", (_event, model: unknown) => {
  if (typeof model !== "string" || !model.trim()) throw new Error("invalid model name");
  return saveModel(model.trim());
});

async function checkForUpdates(): Promise<{ updated: boolean; message: string }> {
  if (!process.env.APPIMAGE) return { updated: false, message: "Self-update is available in the AppImage build." };
  const response = await fetch("https://api.github.com/repos/jonathonp3/sirius-os-harness/releases/latest", {
    headers: { "User-Agent": "Lyra-Electron" },
  });
  if (!response.ok) return { updated: false, message: `Update check failed: HTTP ${response.status}` };
  const release = await response.json() as { assets?: { name: string; browser_download_url: string }[] };
  const asset = release.assets?.find((item) => /^Lyra-.*\.AppImage$/.test(item.name));
  if (!asset) return { updated: false, message: "No AppImage asset found." };
  const version = asset.name.match(/Lyra-(.+)\.AppImage/)?.[1];
  if (!version || version === app.getVersion()) return { updated: false, message: `Lyra ${app.getVersion()} is up to date.` };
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
  name: "Lyra",
  version: app.getVersion(),
  appId: "org.siriusos.Lyra",
  electron: process.versions.electron,
  chrome: process.versions.chrome,
}));

ipcMain.handle("altair:copy-text", (_event, text: unknown) => {
  if (typeof text !== "string") throw new Error("invalid clipboard text");
  clipboard.writeText(text);
  return true;
});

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
  return join(CONFIG, "themes");
}

/// List the custom themes on disk so the renderer can offer them in the
/// Appearance dropdown without knowing the path.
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
ipcMain.handle("altair:pick-folder", async (event) => {
  const owner = BrowserWindow.fromWebContents(event.sender);
  const result = owner
    ? await dialog.showOpenDialog(owner, { properties: ["openDirectory"] })
    : await dialog.showOpenDialog({ properties: ["openDirectory"] });
  return result.canceled || result.filePaths.length === 0 ? null : result.filePaths[0];
});

ipcMain.handle("altair:pick-file", async (event) => {
  const owner = BrowserWindow.fromWebContents(event.sender);
  const result = owner
    ? await dialog.showOpenDialog(owner, {
        properties: ["openFile"],
        filters: [
          { name: "Documents", extensions: ["md", "markdown", "txt", "rst", "adoc", "org", "html", "htm", "json", "csv", "yaml", "yml", "toml", "pdf"] },
          { name: "All files", extensions: ["*"] },
        ],
      })
    : await dialog.showOpenDialog({
        properties: ["openFile"],
        filters: [
          { name: "Documents", extensions: ["md", "markdown", "txt", "rst", "adoc", "org", "html", "htm", "json", "csv", "yaml", "yml", "toml", "pdf"] },
          { name: "All files", extensions: ["*"] },
        ],
      });
  return result.canceled || result.filePaths.length === 0 ? null : result.filePaths[0];
});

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

/// Resolve a path the agent reported into something the desktop can open.
///
/// The agent may name a file relative to the workspace, with `~`, or with an
/// absolute path. Anything outside the home directory is refused so a stray
/// path in model output cannot hand an arbitrary file to the OS.
function resolveAgentPath(raw: string, workspace?: string): string | null {
  const trimmed = raw.trim().replace(/^["'`]|["'`]$/g, "");
  if (!trimmed) return null;
  let full: string;
  if (trimmed === "~") full = HOME;
  else if (trimmed.startsWith("~/")) full = join(HOME, trimmed.slice(2));
  else if (trimmed.startsWith("/")) full = trimmed;
  else if (workspace) full = join(workspace, trimmed);
  else return null;
  const resolved = resolve(full);
  // Allow the home directory and the temp directory. Anything else is refused
  // so a stray path in model output cannot hand an arbitrary file to the OS.
  const allowed = [resolve(HOME), resolve(tmpdir())];
  const inside = allowed.some((root) => resolved === root || resolved.startsWith(root + sep));
  return inside ? resolved : null;
}

ipcMain.handle("altair:file-menu", (event, path: string, workspace?: string) => {
  const window = BrowserWindow.fromWebContents(event.sender) ?? undefined;
  const target = resolveAgentPath(path, workspace);
  const template: Electron.MenuItemConstructorOptions[] = [];
  if (target) {
    template.push({ label: "Open", click: () => void shell.openPath(target) });
    template.push({ label: "Show in file manager", click: () => shell.showItemInFolder(target) });
    template.push({ type: "separator" });
    template.push({ label: "Copy path", click: () => clipboard.writeText(target) });
  } else {
    // Unresolvable or outside the home directory: offer the text only.
    template.push({ label: "Copy path", click: () => clipboard.writeText(path) });
  }
  Menu.buildFromTemplate(template).popup({ window });
});

ipcMain.handle("altair:open-path", async (_event, path: string, workspace?: string) => {
  const target = resolveAgentPath(path, workspace);
  if (!target) return { ok: false, error: "path is outside the home directory" };
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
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
    // Hold a lease for as long as Lyra is open; the helper starts the model
    // service on the first lease and stops it when the last one goes.
    lease("acquire");
    createWindow().catch((error) => {
      dialog.showErrorBox("Lyra failed to start", String(error));
      app.quit();
    });
    app.on("activate", () => {
      if (BrowserWindow.getAllWindows().length === 0) void createWindow();
    });
  });
}

app.on("window-all-closed", () => {
  clearOwnedMemoryProfile();
  server?.kill("SIGTERM");
  server = null;
  app.quit();
});

app.on("before-quit", () => {
  clearOwnedMemoryProfile();
  server?.kill("SIGTERM");
  server = null;
  lease("release");
});
