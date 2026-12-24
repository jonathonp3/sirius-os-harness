import { useEffect, useState } from "react";
import { CUSTOM_PREFIX, useCustomThemes } from "./customThemes";
import { desktop } from "./desktop";

const BUILT_IN_THEMES = [
  "dark",
  "light",
  "cobalt",
  "solarized",
  "kimi",
  "sweet",
  "xterm",
  "dracula",
  "nord",
  "catppuccin-frappe",
  "everblush",
  "horizon",
  "ir-black",
];

export function useAppTheme() {
  const [theme, setTheme] = useState(() => {
    const saved = localStorage.getItem("altair-theme") ?? "dark";
    if (saved.startsWith(CUSTOM_PREFIX)) return saved;
    return BUILT_IN_THEMES.includes(saved) ? saved : "dark";
  });
  const { themes: customThemes } = useCustomThemes(theme, desktop());
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("altair-theme", theme);
  }, [theme]);
  return { theme, setTheme, customThemes };
}
