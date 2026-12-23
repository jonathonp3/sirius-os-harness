import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { DocumentFile, DocumentIndexProgress, DocumentIndexReport, DocumentSource } from "@sirius/harness-ui";
import { desktop } from "@sirius/harness-ui";

function relativePath(path: string, workspacePath: string): string {
  if (!workspacePath) return path;
  const prefix = workspacePath.endsWith("/") ? workspacePath : `${workspacePath}/`;
  return path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

function reportMessage(report: DocumentIndexReport): string {
  const parts = [
    `indexed ${report.indexed}`,
    `unchanged ${report.unchanged}`,
    `removed ${report.removed}`,
    `${report.chunks} chunk(s)`,
  ];
  return parts.join(" · ");
}

export function DocumentsPanel({
  open,
  workspace,
  workspacePath,
  enabled,
  onEnabledChange,
  onClose,
}: {
  open: boolean;
  workspace: string;
  workspacePath: string;
  enabled: boolean;
  onEnabledChange: (enabled: boolean) => void;
  onClose: () => void;
}) {
  const [sources, setSources] = useState<DocumentSource[]>([]);
  const [files, setFiles] = useState<DocumentFile[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [progress, setProgress] = useState<DocumentIndexProgress | null>(null);

  const refresh = useCallback(async () => {
    try {
      const data = await client().documents(workspace);
      setSources(data.sources);
      setFiles(data.files);
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }, [workspace]);

  useEffect(() => {
    if (open) void refresh();
  }, [open, refresh]);

  function showReport(report: DocumentIndexReport) {
    setMessage(reportMessage(report));
    setError(report.errors.join("\n"));
  }

  async function withProgress<T>(operation: Promise<T>): Promise<T> {
    setProgress(null);
    const timer = window.setInterval(() => {
      void client().documentProgress(workspace).then(setProgress).catch(() => { /* progress is optional */ });
    }, 250);
    try {
      return await operation;
    } finally {
      window.clearInterval(timer);
      setProgress(null);
    }
  }

  async function addSource(kind: "file" | "folder" | "code") {
    const bridge = desktop();
    const path = kind === "file"
      ? (bridge?.pickFile ? await bridge.pickFile() : window.prompt("Document file path"))
      : (bridge?.pickFolder ? await bridge.pickFolder() : window.prompt("Document folder path"));
    if (!path) return;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const report = await withProgress(client().addDocumentSource(workspace, path, kind !== "folder"));
      await refresh();
      showReport(report);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function removeSource(source: DocumentSource) {
    if (!window.confirm(`Remove ${source.path} from the document index?`)) return;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const report = await withProgress(client().removeDocumentSource(workspace, source.path));
      await refresh();
      showReport(report);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function reindex() {
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const report = await withProgress(client().reindexDocuments(workspace));
      await refresh();
      showReport(report);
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
          <strong>Documents</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <p className="muted small">
          Only files and folders you add are indexed. The index stays local; retrieved passages are sent with the
          prompt as untrusted reference text.
        </p>
        <label className="setting-row">
          <span>Use documents in chat</span>
          <input
            type="checkbox"
            checked={enabled}
            onChange={(event) => onEnabledChange(event.target.checked)}
          />
        </label>
        <div className="action-row">
          <button className="primary" onClick={() => void addSource("file")} disabled={busy}>Add file…</button>
          <button className="primary" onClick={() => void addSource("folder")} disabled={busy}>Add folder…</button>
          <button className="primary" onClick={() => void addSource("code")} disabled={busy}>Add code folder…</button>
          <button className="ghost" onClick={() => void reindex()} disabled={busy}>Reindex</button>
        </div>
        {busy && (
          <div className="muted small">
            {progress
              ? progress.total
                ? `Indexing ${progress.processed}/${progress.total}${progress.current ? ` · ${relativePath(progress.current, workspacePath)}` : ""}`
                : progress.current || "Indexing…"
              : "Indexing…"}
          </div>
        )}
        {error && <div className="error">{error}</div>}
        {message && <div className="setting-note">{message}</div>}

        <div className="sidebar-label">Sources</div>
        {sources.map((source) => (
          <section className="tool-entry" key={source.path}>
            <div className="tool-entry-head">
              <strong>{relativePath(source.path, workspacePath)}</strong>
              <button className="ghost" onClick={() => void removeSource(source)} disabled={busy}>Remove</button>
            </div>
            <div className="muted small">{source.kind}</div>
          </section>
        ))}
        {!sources.length && <div className="muted small">No document sources added.</div>}

        <div className="sidebar-label">Indexed files</div>
        {files.map((file) => (
          <section className="tool-entry" key={file.path}>
            <div className="tool-entry-head">
              <strong>{relativePath(file.path, workspacePath)}</strong>
              <span className="muted small">{file.chunks} chunk(s)</span>
            </div>
            {file.error && <div className="error">{file.error}</div>}
          </section>
        ))}
        {!files.length && <div className="muted small">No files indexed yet.</div>}
      </aside>
    </div>
  );
}
