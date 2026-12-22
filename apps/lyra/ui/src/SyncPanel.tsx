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
  const [config, setConfig] = useState<SyncConfig>({ folder: "", owner: "", last_sync_at: 0 });
  const [folder, setFolder] = useState("");
  const [owner, setOwner] = useState("");
  const [shared, setShared] = useState<SharedSession[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");

  const refresh = useCallback(async () => {
    try {
      const next = await client().syncStatus();
      setConfig(next.config);
      setFolder(next.config.folder);
      setOwner(next.config.owner);
      setShared(next.shared);
      setError("");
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
      const saved = await client().saveSyncConfig(folder, owner);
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
      const saved = await client().saveSyncConfig(folder, owner);
      setConfig(saved);
      const report = await client().runSync();
      setConfig({ ...saved, last_sync_at: report.synced_at });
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
          Sessions are copied into a shared folder you choose, such as a mounted cloud drive or network folder. Each
          owner gets a separate namespace; other owners&apos; chats appear below as shared sessions. Changing your
          name starts a new namespace.
        </p>
        {error && <div className="error">{error}</div>}
        {status && <div className="setting-note">{status}</div>}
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
