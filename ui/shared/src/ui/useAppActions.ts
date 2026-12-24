import type { Dispatch, SetStateAction } from "react";
import { client } from "../api";
import type { ProfilesResponse } from "../types";
import { desktop } from "./desktop";

export function useAppActions({
  appName,
  setError,
  setProfiles,
  refresh,
  setGitRepositories,
  setGitPermissionStatus,
}: {
  appName: string;
  setError: Dispatch<SetStateAction<string>>;
  setProfiles: Dispatch<SetStateAction<ProfilesResponse | null>>;
  refresh: () => void;
  setGitRepositories: Dispatch<SetStateAction<string[]>>;
  setGitPermissionStatus: Dispatch<SetStateAction<string>>;
}) {
  async function restart() {
    try {
      const native = (window as Window & { altairDesktop?: { restart?: () => Promise<boolean> } }).altairDesktop;
      if (native?.restart) {
        setError(`Restarting ${appName}…`);
        await native.restart();
        return;
      }
      await client().restart();
      setError(`Restarting ${appName}… waiting for the server`);
      for (let i = 0; i < 60; i++) {
        await new Promise((resolve) => setTimeout(resolve, 500));
        try {
          const health = await fetch("/api/health");
          if (health.ok) { window.location.reload(); return; }
        } catch { /* restarting */ }
      }
      setError(`Restart timed out. Relaunch ${appName}.`);
    } catch (err) {
      setError(String(err));
    }
  }

  async function selectProfile(name: string) {
    try {
      await client().selectProfile(name);
      setProfiles((current) => current ? { ...current, active: name } : current);
      setError(`Profile saved. Restart ${appName} to apply it.`);
    } catch (err) {
      setError(String(err));
    }
  }

  async function selectProvider(id: string) {
    try {
      await client().selectProvider(id);
      await refresh();
    } catch (err) {
      setError(String(err));
    }
  }

  async function addGitRepository() {
    const bridge = desktop();
    const path = bridge?.pickFolder ? await bridge.pickFolder() : window.prompt("Git repository path");
    if (!path) return;
    try {
      setGitRepositories(await client().addGitRepository(path));
      setGitPermissionStatus("Repository allowed.");
      setError("");
    } catch (err) {
      const message = String(err);
      setGitPermissionStatus(message);
      setError(message);
    }
  }

  async function removeGitRepository(path: string) {
    try {
      setGitRepositories(await client().removeGitRepository(path));
      setGitPermissionStatus("Repository removed.");
      setError("");
    } catch (err) {
      const message = String(err);
      setGitPermissionStatus(message);
      setError(message);
    }
  }

  return { restart, selectProfile, selectProvider, addGitRepository, removeGitRepository };
}
