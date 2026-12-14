import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { MemoryEntry } from "@sirius/harness-ui";

export function MemoryPanel({ open, workspace, onClose }: { open: boolean; workspace: string; onClose: () => void }) {
  const [entries, setEntries] = useState<MemoryEntry[]>([]);
  const [error, setError] = useState("");

  const refresh = useCallback(() => {
    setError("");
    void client().memory(workspace).then(setEntries).catch((err) => setError(String(err)));
  }, [workspace]);

  useEffect(() => {
    if (open) refresh();
  }, [open, refresh]);

  const act = (promise: Promise<void>) => {
    setError("");
    void promise.then(refresh).catch((err) => setError(String(err)));
  };

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>Memory</strong><button className="ghost" onClick={onClose}>Close</button></header>
        <p className="muted small">Pinned entries are injected into every chat. Delete anything wrong or obsolete.</p>
        {error && <div className="error">{error}</div>}
        {entries.map((entry) => (
          <section className="tool-entry" key={entry.id}>
            <div className="muted small">#{entry.id} · {entry.kind} · {entry.scope}{entry.pinned ? " · pinned" : ""}</div>
            <div>{entry.text}</div>
            <div className="action-row">
              <button className="ghost" onClick={() => act(client().pinMemory(entry.id, !entry.pinned))}>
                {entry.pinned ? "Unpin" : "Pin"}
              </button>
              <button className="ghost" onClick={() => act(client().forgetMemory(entry.id))}>Delete</button>
            </div>
          </section>
        ))}
        {!entries.length && !error && <div className="muted small">No durable memory for this workspace yet.</div>}
      </aside>
    </div>
  );
}
