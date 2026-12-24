import { useEffect } from "react";

export function useGlobalShortcuts({
  onEscape,
  onTogglePalette,
  onNewChat,
  onOpenSettings,
}: {
  onEscape: () => void;
  onTogglePalette: () => void;
  onNewChat: () => void;
  onOpenSettings: () => void;
}) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (event.key === "Escape") {
        onEscape();
      }
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        onTogglePalette();
      }
      if (mod && event.key.toLowerCase() === "n") {
        event.preventDefault();
        onNewChat();
      }
      if (mod && event.key === ",") {
        event.preventDefault();
        onOpenSettings();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
