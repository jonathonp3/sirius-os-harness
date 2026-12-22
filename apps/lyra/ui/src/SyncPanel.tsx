import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { SharedSession, SyncConfig } from "@sirius/harness-ui";

export function SyncPanel({
  open,
  onClose,
  onSessionsChanged,
}: {
  open: boolean;
  onClose: () => void;
  onSessionsChanged: () => void;
}) {
  const [config, setConfig] = useState<SyncConfig>({
    mode: "folder",
    folder: "",
    owner: "",
    server_url: "",
    token: "",
    last_sync_at: 0,
  });
  const [mode, setMode] = useState<"folder" | "hosted">("folder");
  const [folder, setFolder] = useState("");
  const [owner, setOwner] = useState("");
  const [serverUrl, setServerUrl] = useState("");
  const [token, setToken] = useState("");
  const [shared, setShared] = useState<SharedSession[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");

  const refresh = useCallback(async () => {
    try {
      const next = await client().syncStatus();
      setConfig(next.config);
      setMode(next.config.mode === "hosted" ? "hosted" : "folder");
      setFolder(next.config.folder);
      setOwner(next.config.owner);
      setServerUrl(next.config.server_url);
      setToken(next.config.token);
      setShared(next.shared);
      setError(next.shared_error ?? "");
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    if (open) void refresh();
  }, [open, refresh]);

  async function save() {
    setBusy(true);
    setError("");
    try {
      const saved = mode === "hosted"
        ? await client().saveHostedSyncConfig(serverUrl, token)
        : await client().saveSyncConfig(folder, owner);
      setConfig(saved);
      setStatus("Sync settings saved.");
      const next = await client().syncStatus();
      setShared(next.shared);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function runSync() {
    setBusy(true);
    setError("");
    setStatus("Syncing…");
    try {
      const saved = mode === "hosted"
        ? await client().saveHostedSyncConfig(serverUrl, token)
        : await client().saveSyncConfig(folder, owner);
      setConfig(saved);
      const report = await client().runSync();
      setConfig({ ...saved, last_sync_at: report.synced_at });
      if (mode === "hosted") setOwner(report.owner);
      setStatus(
        `Synced as ${report.owner} · pushed ${report.pushed} · pulled ${report.pulled} · unchanged ${report.unchanged} · ${report.shared.length} shared`,
      );
      setShared(report.shared);
      onSessionsChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function importSession(session: SharedSession) {
    setBusy(true);
    setError("");
    try {
      const imported = await client().importSharedSession(session.owner_id, session.id);
      setStatus(`Imported: ${imported.title || "shared chat"}`);
      onSessionsChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Sync &amp; sharing</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <p className="muted small">
          Sync through a shared folder or an authenticated hosted sync server. Sessions are copied into the selected
          namespace; other owners&apos; chats appear below as shared sessions.
        </p>
        {error && <div className="error">{error}</div>}
        {status && <div className="setting-note">{status}</div>}
        <div className="action-row sync-mode-row">
          <button
            className={mode === "folder" ? "primary" : ""}
            onClick={() => setMode("folder")}
            disabled={busy}
          >
            Shared folder
          </button>
          <button
            className={mode === "hosted" ? "primary" : ""}
            onClick={() => setMode("hosted")}
            disabled={busy}
          >
            Hosted server
          </button>
        </div>
        {mode === "folder" ? (
          <>
            <label className="sync-field">
              <span>Your name</span>
              <input
                value={owner}
                onChange={(event) => setOwner(event.target.value)}
                placeholder="Owner name shown to other people"
              />
            </label>
            <label className="sync-field">
              <span>Sync folder</span>
              <input
                value={folder}
                onChange={(event) => setFolder(event.target.value)}
                placeholder="/path/to/a/cloud-synced/folder"
              />
            </label>
          </>
        ) : (
          <>
            <label className="sync-field">
              <span>Sync server URL</span>
              <input
                value={serverUrl}
                onChange={(event) => setServerUrl(event.target.value)}
                placeholder="https://harness.example.com:8798"
              />
            </label>
            <label className="sync-field">
              <span>Account token</span>
              <input
                type="password"
                value={token}
                onChange={(event) => setToken(event.target.value)}
                placeholder="Token issued by the sync server administrator"
              />
            </label>
            <div className="setting-note">
              Hosted sync uses per-account bearer tokens and a server-side account namespace. Ask the server
              administrator for an account token.
            </div>
          </>
        )}
        <div className="action-row">
          <button onClick={() => void save()} disabled={busy}>Save</button>
          <button className="primary" onClick={() => void runSync()} disabled={busy}>
            {busy ? "Syncing…" : "Sync now"}
          </button>
        </div>
        <div className="setting-note">
          {config.last_sync_at ? "Sync has run before." : "Not synced yet."}
        </div>
        <h3>Shared sessions</h3>
        {shared.map((session) => (
          <section className="tool-entry" key={`${session.owner_id}-${session.id}`}>
            <div className="tool-entry-head">
              <strong>{session.title}</strong>
              <span className="muted small">{session.owner}</span>
            </div>
            <div className="muted small">
              {session.model} · {session.workspace_name} · {session.message_count} message(s)
            </div>
            <button className="ghost" onClick={() => void importSession(session)} disabled={busy}>
              Import copy
            </button>
          </section>
        ))}
        {!shared.length && <div className="muted small">No shared sessions from other owners yet.</div>}
      </aside>
    </div>
  );
}
