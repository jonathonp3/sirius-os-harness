import { useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { client } from "../api";
import type {
  PluginInfo,
  ProfilesResponse,
  ProviderStatus,
  SessionSummary,
  SkillInfo,
  Workspace,
} from "../types";

export function useHarnessData({
  workspace,
  setWorkspace,
  setOpenWorkspaces,
  setError,
  setProviders,
}: {
  workspace: string;
  setWorkspace: Dispatch<SetStateAction<string>>;
  setOpenWorkspaces: Dispatch<SetStateAction<string[]>>;
  setError: Dispatch<SetStateAction<string>>;
  setProviders: Dispatch<SetStateAction<ProviderStatus | null>>;
}) {
  const [profiles, setProfiles] = useState<ProfilesResponse | null>(null);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  const [gitRepositories, setGitRepositories] = useState<string[]>([]);
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [plugins, setPlugins] = useState<PluginInfo[]>([]);

  async function refresh() {
    try {
      const [nextProviders, nextProfiles, nextSessions, nextWorkspaces, nextGitRepositories] = await Promise.all([
        client().providers(), client().profiles(), client().sessions(), client().workspaces(), client().gitRepositories(),
      ]);
      setProviders(nextProviders);
      setProfiles(nextProfiles);
      setSessions(nextSessions);
      setWorkspaces(nextWorkspaces);
      setGitRepositories(nextGitRepositories);
      setSkills(await client().skills());
      setPlugins(await client().plugins());
      if (!nextWorkspaces.some((item) => item.id === workspace)) {
        setWorkspace("home");
      }
      setOpenWorkspaces((current) => {
        const valid = current.filter((id) => nextWorkspaces.some((item) => item.id === id));
        const base = valid.length ? valid : [nextWorkspaces.some((item) => item.id === workspace) ? workspace : "home"];
        return base.includes(workspace) ? base : [...base, workspace];
      });
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  return {
    profiles,
    setProfiles,
    sessions,
    setSessions,
    workspaces,
    setWorkspaces,
    gitRepositories,
    setGitRepositories,
    skills,
    setSkills,
    plugins,
    setPlugins,
    refresh,
  };
}
