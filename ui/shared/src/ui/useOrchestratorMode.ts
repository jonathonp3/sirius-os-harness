import { useEffect, useState } from "react";
import { client } from "../api";

export function useOrchestratorMode() {
  const [orchestrator, setOrchestrator] = useState(() => localStorage.getItem("altair-orchestrator") ?? "off");
  useEffect(() => {
    localStorage.setItem("altair-orchestrator", orchestrator);
  }, [orchestrator]);
  useEffect(() => {
    client().mode()
      .then(({ mode }) => setOrchestrator(mode === "orchestrator" ? "on" : "off"))
      .catch(() => { /* older backend, keep the cached value */ });
  }, []);
  function changeOrchestrator(value: string) {
    setOrchestrator(value);
    void client().setMode(value === "on" ? "orchestrator" : "chat").catch(() => { /* keep local */ });
  }
  return { orchestrator, changeOrchestrator };
}
