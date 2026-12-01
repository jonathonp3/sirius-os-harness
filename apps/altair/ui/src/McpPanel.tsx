import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { McpStatus } from "@sirius/harness-ui";

export function McpPanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!open) return;
    setError("");
    void client().mcpStatus().then(setStatus).catch((err) => setError(String(err)));
  }, [open]);
  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>MCP</strong><button className="ghost" onClick={onClose}>Close</button></header>
        {error && <div className="error">{error}</div>}
        {status?.servers.map((server) => (
          <section className="tool-entry" key={server.name}>
            <strong>{server.name}</strong>
            <div className="muted small">{server.transport} · {server.tools.length} tools</div>
            {server.tools.map((tool) => <div key={tool.name}><code>{tool.call_name}</code> {tool.description}</div>)}
          </section>
        ))}
        {status?.failures.map((failure) => (
          <section className="tool-entry" key={failure.name}>
            <strong>{failure.name}</strong><div className="error">{failure.error}</div>
          </section>
        ))}
        {!status?.servers.length && !error && <div className="muted small">No MCP servers connected.</div>}
      </aside>
    </div>
  );
}
