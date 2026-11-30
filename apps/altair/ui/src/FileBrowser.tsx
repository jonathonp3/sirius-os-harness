import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { Workspace, WorkspaceEntry } from "@sirius/harness-ui";
import { FileEditor } from "./FileEditor";

export function FileBrowser({
  open,
  onClose,
  onAttach,
}: {
  open: boolean;
  onClose: () => void;
  onAttach: (name: string, content: string) => void;
}) {
  const [workspaces, setWorkspaces] = useState<Workspace[]>([]);
  const [workspace, setWorkspace] = useState("home");
  const [path, setPath] = useState("");
  const [entries, setEntries] = useState<WorkspaceEntry[]>([]);
  const [preview, setPreview] = useState<{ path: string; content: string } | null>(null);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!open) return;
    setError("");
    void client().workspaces().then((items) => {
      setWorkspaces(items);
      if (items.length && !items.some((item) => item.id === workspace)) setWorkspace(items[0].id);
    }).catch((err) => setError(String(err)));
  }, [open]);

  useEffect(() => {
    if (!open) return;
    setPreview(null);
    setEditing(false);
    void client().files(workspace, path).then((result) => setEntries(result.entries))
      .catch((err) => { setEntries([]); setError(String(err)); });
  }, [open, workspace, path]);

  if (!open) return null;

  const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";

  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="files-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Workspace</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <select value={workspace} onChange={(event) => { setWorkspace(event.target.value); setPath(""); }}>
          {workspaces.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
        <div className="files-path">
          <button className="ghost" onClick={() => { setPath(parent); }} disabled={!path}>↑</button>
          <code>/{path || ""}</code>
        </div>
        {error && <div className="error">{error}</div>}
        <div className="files-list">
          {entries.map((entry) => (
            <button
              key={entry.path}
              className="file-row"
              onClick={() => entry.is_dir
                ? setPath(entry.path)
                : void client().file(workspace, entry.path).then((file) => setPreview(file)).catch((err) => setError(String(err)))}
            >
              <span>{entry.is_dir ? "▸ " : "· "}{entry.name}</span>
              {!entry.is_dir && <small>{entry.size} B</small>}
            </button>
          ))}
          {!entries.length && !error && <div className="muted small">Empty directory.</div>}
        </div>
        {preview && !editing && (
          <div className="file-preview">
            <div className="file-preview-head">
              <code>{preview.path}</code>
              <div className="file-preview-actions">
                <button onClick={() => { onAttach(preview.path.split("/").pop() || "file", preview.content); setPreview(null); }}>Attach</button>
                <button onClick={() => setEditing(true)}>Edit</button>
              </div>
            </div>
            <pre>{preview.content.slice(0, 20000)}</pre>
          </div>
        )}
        {preview && editing && (
          <FileEditor
            workspace={workspace}
            path={preview.path}
            initial={preview.content}
            onClose={() => setEditing(false)}
            onSaved={(content) => setPreview({ ...preview, content })}
          />
        )}
      </aside>
    </div>
  );
}
