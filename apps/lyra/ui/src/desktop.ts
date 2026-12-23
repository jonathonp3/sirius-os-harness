/**
 * Typed access to the Electron preload bridge.
 *
 * The bridge is absent when the UI runs in a plain browser (`pnpm dev`), so
 * every helper here is optional and callers must handle `undefined`. Keeping
 * the shape in one place stops the same inline cast being repeated at each
 * call site and drifting out of sync with `preload.ts`.
 */

export interface CustomTheme {
  id: string;
  name: string;
  path: string;
}

export type TunableValues = {
  max_tokens?: number | null;
  max_steps?: number | null;
  temperature?: number | null;
  max_children?: number | null;
  max_depth?: number | null;
};

export interface AppInfo {
  name: string;
  version: string;
  appId: string;
  electron: string;
  chrome: string;
}

export interface DesktopBridge {
  restart?: () => Promise<boolean>;
  checkForUpdates?: () => Promise<{ updated: boolean; message: string }>;
  fileMenu?: (path: string, workspace?: string) => Promise<void>;
  listThemes?: () => Promise<CustomTheme[]>;
  readTheme?: (id: string) => Promise<{ ok: boolean; css?: string; error?: string }>;
  openExternal?: (url: string) => Promise<{ ok: boolean; error?: string }>;
  pickFolder?: () => Promise<string | null>;
  pickFile?: () => Promise<string | null>;
  getTunables?: () => Promise<TunableValues>;
  saveTunables?: (value: TunableValues) => Promise<TunableValues>;
  appInfo?: () => Promise<AppInfo>;
  copyText?: (text: string) => Promise<boolean>;
}

export function desktop(): DesktopBridge | undefined {
  return (window as Window & { altairDesktop?: DesktopBridge }).altairDesktop;
}

/** Open a URL in the system browser, falling back to a normal tab. */
export function openExternal(url: string): void {
  const bridge = desktop();
  if (bridge?.openExternal) {
    void bridge.openExternal(url);
    return;
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
