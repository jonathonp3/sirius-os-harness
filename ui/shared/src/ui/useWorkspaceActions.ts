import type { Dispatch, SetStateAction } from "react";
import { client } from "../api";
import type { Workspace } from "../types";
import { desktop } from "./desktop";

export function useWorkspaceActions({
  workspace,
  setWorkspace,
  workspaces,
  setWorkspaces,
  openWorkspaces,
  setOpenWorkspaces,
  activeSession,
  newChat,
  workspaceDraft,
  setWorkspaceDraft,
  setWorkspaceError,
  setError,
  refresh,
}: {
  workspace: string;
  setWorkspace: Dispatch<SetStateAction<string>>;
  workspaces: Workspace[];
  setWorkspaces: Dispatch<SetStateAction<Workspace[]>>;
  openWorkspaces: string[];
  setOpenWorkspaces: Dispatch<SetStateAction<string[]>>;
  activeSession?: string;
  newChat: () => void;
  workspaceDraft: string | null;
  setWorkspaceDraft: Dispatch<SetStateAction<string | null>>;
  setWorkspaceError: Dispatch<SetStateAction<string>>;
  setError: Dispatch<SetStateAction<string>>;
  refresh: () => void;
}) {
  function chooseWorkspace(id: string, resetChat = true) {
    setWorkspace(id);
    setOpenWorkspaces((current) => current.includes(id) ? current : [...current, id]);
    if (resetChat && activeSession) newChat();
  }

  function closeWorkspaceTab(id: string) {
    setOpenWorkspaces((current) => {
      if (current.length <= 1) return current;
      const next = current.filter((item) => item !== id);
      if (id === workspace) chooseWorkspace(next[Math.max(0, current.indexOf(id) - 1)]);
      return next;
    });
  }

  async function removeWorkspace(item: Workspace) {
    if (item.builtin) return;
    if (!window.confirm(`Remove workspace \"${item.name}\"? The folder and its files are not deleted.`)) return;
    try {
      await client().deleteWorkspace(item.id);
      const remaining = workspaces.filter((candidate) => candidate.id !== item.id);
      setWorkspaces(remaining);
      const fallback = remaining.find((candidate) => candidate.builtin)?.id ?? "home";
      setOpenWorkspaces((current) => {
        const next = current.filter((id) => id !== item.id);
        return next.length ? next : [fallback];
      });
      if (workspace === item.id) chooseWorkspace(fallback);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  }

  async function createWorkspaceAt(path: string) {
    const cleaned = path.trim();
    if (!cleaned) return;
    const name = cleaned.replace(/\/$/, "").split("/").filter(Boolean).pop() || "Workspace";
    try {
      const created = await client().createWorkspace(name, cleaned);
      await refresh();
      chooseWorkspace(created.id);
      setWorkspaceDraft(null);
      setWorkspaceError("");
    } catch (err) {
      setWorkspaceError(String(err));
      setError(String(err));
    }
  }

  function addWorkspace() {
    const bridge = desktop();
    if (bridge?.pickFolder) {
      void bridge.pickFolder()
        .then((path) => { if (path) return createWorkspaceAt(path); })
        .catch((err) => setError(String(err)));
      return;
    }
    setWorkspaceError("");
    setWorkspaceDraft("");
  }

  async function submitWorkspace() {
    await createWorkspaceAt(workspaceDraft ?? "");
  }

  return {
    chooseWorkspace,
    closeWorkspaceTab,
    removeWorkspace,
    createWorkspaceAt,
    addWorkspace,
    submitWorkspace,
  };
}
