import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { McpStatus } from "@sirius/harness-ui";

export function McpPanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [verified, setVerified] = useState<Record<string, string>>({});

  const refresh = useCallback(() => {
    setError("");
    void client().mcpStatus().then(setStatus).catch((err) => setError(String(err)));
  }, []);

  useEffect(() => {
    if (!open) return;
    setVerified({});
    refresh();
  }, [open, refresh]);

  const verify = (name: string) => {
    setBusy(name);
    setError("");
    void client()
      .mcpVerify(name)
      .then((result) => {
        setVerified((prev) => ({
          ...prev,
          [name]: result.error ? `verify failed: ${result.error}` : `verified · ${result.tool_count ?? 0} tools`,
        }));
        refresh();
      })
      .catch((err) => setVerified((prev) => ({ ...prev, [name]: `verify failed: ${String(err)}` })))
      .finally(() => setBusy(""));
  };

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>MCP</strong><button className="ghost" onClick={onClose}>Close</button></header>
        {error && <div className="error">{error}</div>}
        {status?.servers.map((server) => (
          <section className="tool-entry" key={server.name}>
            <strong>{server.name}</strong>
            <div className="muted small">
              {server.transport} · {server.tools.length} tools · {server.state === "running" ? "running" : "idle (starts on first call)"}
            </div>
            {verified[server.name] && <div className="muted small">{verified[server.name]}</div>}
            <button className="ghost" disabled={busy === server.name} onClick={() => verify(server.name)}>
              {busy === server.name ? "Verifying…" : "Verify"}
            </button>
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
