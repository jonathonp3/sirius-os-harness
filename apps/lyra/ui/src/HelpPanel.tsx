import { useState } from "react";
import { client } from "@sirius/harness-ui";
import type { ProfilesResponse, ProviderStatus } from "@sirius/harness-ui";
import { desktop } from "./desktop";
import type { AppInfo } from "./desktop";

export function HelpPanel({
  open,
  onClose,
  providers,
  profiles,
  appInfo,
  onRestart,
}: {
  open: boolean;
  onClose: () => void;
  providers: ProviderStatus | null;
  profiles: ProfilesResponse | null;
  appInfo: AppInfo | null;
  onRestart: () => void;
}) {
  const [probe, setProbe] = useState("");
  const [copied, setCopied] = useState("");
  const [updateStatus, setUpdateStatus] = useState("");

  if (!open) return null;

  const diagnostics = [
    `Application: ${appInfo?.name ?? "Lyra"}`,
    `Version: ${appInfo?.version ?? "—"}`,
    `Application ID: ${appInfo?.appId ?? "org.siriusos.Lyra"}`,
    `Electron: ${appInfo?.electron ?? "—"}`,
    `Chromium: ${appInfo?.chrome ?? "—"}`,
    `Provider: ${providers?.current_provider ?? "—"}`,
    `Model: ${providers?.current_model ?? "—"}`,
    `Endpoint: ${providers?.current_endpoint ?? "—"}`,
    `Registry: ${profiles?.source ?? "—"}`,
    `Secrets: ${providers?.secrets_path ?? "—"}`,
    `Model server probe: ${probe || "not run"}`,
  ].join("\n");

  async function probeModelServer() {
    setProbe("Testing…");
    try {
      await client().models();
      setProbe("Reachable");
    } catch (error) {
      setProbe(`Unavailable — ${String(error)}`);
    }
  }

  async function copyDiagnostics() {
    try {
      await navigator.clipboard.writeText(diagnostics);
      setCopied("Diagnostics copied to the clipboard.");
    } catch {
      setCopied("Could not copy diagnostics.");
    }
  }

  function checkUpdates() {
    const bridge = desktop();
    if (!bridge?.checkForUpdates) {
      setUpdateStatus("Updates are available in the native AppImage.");
      return;
    }
    setUpdateStatus("Checking for updates…");
    void bridge.checkForUpdates()
      .then((result) => setUpdateStatus(result.message))
      .catch((error) => setUpdateStatus(String(error)));
  }

  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>Help &amp; diagnostics</strong><button className="ghost" onClick={onClose}>Close</button></header>
        <section className="tool-entry">
          <strong>Runtime diagnostics</strong>
          <div className="setting-row"><span>Version</span><code>{appInfo?.version ?? "—"}</code></div>
          <div className="setting-row"><span>Provider</span><code>{providers?.current_provider ?? "—"}</code></div>
          <div className="setting-row"><span>Model</span><code>{providers?.current_model ?? "—"}</code></div>
          <div className="setting-row"><span>Endpoint</span><code>{providers?.current_endpoint ?? "—"}</code></div>
          <div className="setting-row"><span>Registry</span><code>{profiles?.source ?? "—"}</code></div>
          <div className="setting-row"><span>Secrets file</span><code>{providers?.secrets_path ?? "—"}</code></div>
          <div className="action-row">
            <button onClick={() => void probeModelServer()}>Test model server</button>
            <button onClick={() => void copyDiagnostics()}>Copy diagnostics</button>
          </div>
          {probe && <div className={`setting-note ${probe === "Reachable" ? "ok" : "warn"}`}>{probe}</div>}
          {copied && <div className="setting-note">{copied}</div>}
        </section>
        <section className="tool-entry">
          <strong>Troubleshooting</strong>
          <div className="setting-note">Model server not responding</div>
          <div className="muted small">Check the endpoint above and that llama-server is running. Restart Lyra after changing the model or endpoint.</div>
          <div className="setting-note">Model switch failed</div>
          <div className="muted small">Use Settings → Models and inspect the llama-server service log. The model must finish loading before a chat can use it.</div>
          <div className="setting-note">Download cancelled or stalled</div>
          <div className="muted small">Use Cancel download in Settings → Hugging Face, then start the install again.</div>
          <div className="setting-note">MCP server errors</div>
          <div className="muted small">Open MCP, select the failing server, and use Verify to see its tool and failure state.</div>
        </section>
        <section className="tool-entry">
          <strong>Updates and restart</strong>
          <div className="action-row">
            <button onClick={checkUpdates}>Check for updates</button>
            <button onClick={() => void onRestart()}>Restart Lyra</button>
          </div>
          {updateStatus && <div className="setting-note">{updateStatus}</div>}
        </section>
      </aside>
    </div>
  );
}
