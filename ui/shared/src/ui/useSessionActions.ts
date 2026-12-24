import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import { client } from "../api";
import type { SessionSummary } from "../types";
import type { ChatItem } from "./chat";
import { makeId } from "./chat";

export function useSessionActions({
  setItems,
  session,
  restoredSession,
  setActiveSession,
  setError,
  selected,
  setSelected,
  setSelectMode,
  setSessions,
  exportFormat,
  renameText,
  setRenaming,
  setRenameText,
  setWorkspace,
  setOpenWorkspaces,
  onResetFeedback,
}: {
  setItems: Dispatch<SetStateAction<ChatItem[]>>;
  session: MutableRefObject<string | undefined>;
  restoredSession: MutableRefObject<boolean>;
  setActiveSession: Dispatch<SetStateAction<string | undefined>>;
  setError: Dispatch<SetStateAction<string>>;
  selected: Set<string>;
  setSelected: Dispatch<SetStateAction<Set<string>>>;
  setSelectMode: Dispatch<SetStateAction<boolean>>;
  setSessions: Dispatch<SetStateAction<SessionSummary[]>>;
  exportFormat: string;
  renameText: string;
  setRenaming: Dispatch<SetStateAction<string | null>>;
  setRenameText: Dispatch<SetStateAction<string>>;
  setWorkspace: Dispatch<SetStateAction<string>>;
  setOpenWorkspaces: Dispatch<SetStateAction<string[]>>;
  onResetFeedback?: () => void;
}) {
  function newChat() {
    setItems([]);
    onResetFeedback?.();
    session.current = undefined;
    setActiveSession(undefined);
    restoredSession.current = true;
  }

  async function openSession(id: string) {
    try {
      const detail = await client().session(id);
      session.current = id;
      setActiveSession(id);
      const workspaceId = detail.session.workspace;
      if (workspaceId) {
        setWorkspace(workspaceId);
        setOpenWorkspaces((current) => current.includes(workspaceId)
          ? current
          : [...current, workspaceId]);
      }
      setItems(
        detail.messages
          .map((message, index) => ({ message, index }))
          .filter(({ message }) => message.role !== "system")
          .map(({ message, index }) => ({
            id: makeId(),
            role: message.role === "user" ? "user" : message.role === "tool" ? "notice" : "assistant",
            text: message.content ?? "",
            messageIndex: index,
          })),
      );
      onResetFeedback?.();
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  async function renameSession(id: string) {
    const title = renameText.trim();
    try {
      const updated = await client().updateSession(id, { title });
      setSessions((current) => current.map((item) => item.id === id ? updated : item));
      setRenaming(null);
      setRenameText("");
    } catch (err) {
      setError(String(err));
    }
  }

  async function togglePin(item: SessionSummary) {
    try {
      const updated = await client().updateSession(item.id, { pinned: !item.pinned });
      setSessions((current) => current.map((row) => row.id === item.id ? updated : row));
    } catch (err) {
      setError(String(err));
    }
  }

  async function deleteSession(item: SessionSummary) {
    if (!window.confirm(`Delete “${item.title || item.id}”?`)) return;
    try {
      await client().deleteSession(item.id);
      setSessions((current) => current.filter((row) => row.id !== item.id));
      if (session.current === item.id) {
        session.current = undefined;
        setActiveSession(undefined);
        setItems([]);
      }
    } catch (err) {
      setError(String(err));
    }
  }

  async function deleteSelected() {
    if (!selected.size || !window.confirm(`Delete ${selected.size} chat(s)?`)) return;
    try {
      for (const id of Array.from(selected)) {
        await client().deleteSession(id);
      }
      setSessions((current) => current.filter((item) => !selected.has(item.id)));
      setSelected(new Set());
      setSelectMode(false);
    } catch (err) {
      setError(String(err));
    }
  }

  async function exportSelected() {
    for (const id of selected) window.open(client().exportUrl(id, exportFormat), "_blank");
  }

  function age(timestamp?: number) {
    if (!timestamp) return "";
    const seconds = Math.max(0, Math.floor(Date.now() / 1000) - timestamp);
    if (seconds < 60) return "now";
    if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
    if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
    return `${Math.floor(seconds / 86400)}d`;
  }

  return { newChat, openSession, renameSession, togglePin, deleteSession, deleteSelected, exportSelected, age };
}
