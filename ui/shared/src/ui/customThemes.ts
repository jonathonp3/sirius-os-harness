/**
 * Load custom CSS themes from `~/.config/<app>/themes/*.css`.
 *
 * A theme is a plain stylesheet that targets `html[data-theme="custom-<id>"]`.
 * The app sets that attribute on `<html>` exactly as it does for a built-in
 * theme, so a custom theme is just more CSS in the same cascade and cannot
 * reach outside the document.
 *
 * The file is read through the Electron bridge because the renderer is
 * sandboxed and has no filesystem access. In a plain browser there is no
 * bridge, so no custom themes are offered.
 */

import { useCallback, useEffect, useState } from "react";

export interface CustomTheme {
  id: string;
  name: string;
  path: string;
}

export interface CustomThemeBridge {
  listThemes?: () => Promise<CustomTheme[]>;
  readTheme?: (id: string) => Promise<{ ok: boolean; css?: string; error?: string }>;
}

/** Prefix that marks a theme id as custom in the saved preference. */
export const CUSTOM_PREFIX = "custom-";

export function isCustomTheme(id: string): boolean {
  return id.startsWith(CUSTOM_PREFIX);
}

/** The on-disk id behind a `custom-<id>` theme value. */
export function customThemeId(value: string): string {
  return value.slice(CUSTOM_PREFIX.length);
}

/**
 * Discover the custom themes and inject the active one.
 *
 * Returns the list for the dropdown and the currently applied custom theme.
 * The injected `<style>` element is replaced whenever the selection changes
 * and removed when a built-in theme is chosen, so a stale sheet can never
 * outlive its selection.
 */
export function useCustomThemes(
  theme: string,
  bridge?: CustomThemeBridge,
): { themes: CustomTheme[]; error: string | null } {
  const [themes, setThemes] = useState<CustomTheme[]>([]);
  const [error, setError] = useState<string | null>(null);

  // Discover once on mount. A theme added while the app runs appears on the
  // next launch, which keeps this from polling the disk.
  useEffect(() => {
    if (!bridge?.listThemes) return;
    let cancelled = false;
    void bridge.listThemes().then((found) => {
      if (!cancelled) setThemes(found);
    }).catch(() => { /* a missing directory is not an error */ });
    return () => { cancelled = true; };
  }, [bridge]);

  const apply = useCallback(async (id: string) => {
    const elementId = "custom-theme-style";
    document.getElementById(elementId)?.remove();
    if (!bridge?.readTheme) return;
    const result = await bridge.readTheme(id);
    if (!result.ok || typeof result.css !== "string") {
      setError(result.error ?? "could not read the theme");
      return;
    }
    setError(null);
    const style = document.createElement("style");
    style.id = elementId;
    style.textContent = result.css;
    document.head.appendChild(style);
  }, [bridge]);

  useEffect(() => {
    if (!isCustomTheme(theme)) {
      document.getElementById("custom-theme-style")?.remove();
      return;
    }
    void apply(customThemeId(theme));
  }, [theme, apply]);

  return { themes, error };
}
