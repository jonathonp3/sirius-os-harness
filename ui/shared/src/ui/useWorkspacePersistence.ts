import { useEffect } from "react";

export function useWorkspacePersistence(workspace: string, openWorkspaces: string[]) {
  useEffect(() => {
    localStorage.setItem("altair-workspace", workspace);
  }, [workspace]);
  useEffect(() => {
    localStorage.setItem("altair-workspace-tabs", JSON.stringify(openWorkspaces));
  }, [openWorkspaces]);
}
