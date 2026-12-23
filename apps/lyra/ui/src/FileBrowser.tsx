import { useEffect, useRef, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { Workspace, WorkspaceEntry } from "@sirius/harness-ui";
import { FileEditor } from "@sirius/harness-ui";

export function FileBrowser({
  open,
  workspace,
  workspaces,
  workspacePath,
  onWorkspaceChange,
  onClose,
  onAttach,
}: {
  open: boolean;
  workspace: string;
  workspaces: Workspace[];
  workspacePath: string;
  onWorkspaceChange: (id: string) => void;
  onClose: () => void;
  onAttach: (name: string, content: string) => void;
}) {
  const [path, setPath] = useState("");
  const [entries, setEntries] = useState<WorkspaceEntry[]>([]);
  const [preview, setPreview] = useState<{ path: string; content: string } | null>(null);
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState("");
  const [tick, setTick] = useState(0);
  const [binary, setBinary] = useState<{ path: string; url: string } | null>(null);
  const uploadInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setError("");
    setPath("");
  }, [open, workspace]);

  useEffect(() => {
    if (!open) return;
    setPreview(null);
    setEditing(false);
    setBinary(null);
    void client().files(workspace, path).then((result) => setEntries(result.entries))
      .catch((err) => { setEntries([]); setError(String(err)); });
  }, [open, workspace, path, tick]);

  async function createEntry(directory: boolean) {
    const name = window.prompt(directory ? "New folder name" : "New file name");
    if (!name || !name.trim()) return;
    try {
      await client().createEntry(workspace, path, name.trim(), directory);
      setTick((value) => value + 1);
    } catch (err) {
      setError(String(err));
    }
  }

  async function renamePreview() {
    if (!preview) return;
    const name = window.prompt("Rename to", preview.path.split("/").pop() || "");
    if (!name || !name.trim()) return;
    try {
      await client().renameEntry(workspace, preview.path, name.trim());
      setPreview(null);
      setEditing(false);
      setTick((value) => value + 1);
    } catch (err) {
      setError(String(err));
    }
  }

  async function deletePreview() {
    if (!preview || !window.confirm(`Delete ${preview.path}?`)) return;
    try {
      await client().deleteEntry(workspace, preview.path);
      setPreview(null);
      setEditing(false);
      setTick((value) => value + 1);
    } catch (err) {
      setError(String(err));
    }
  }

  async function upload(files: FileList | null) {
    if (!files) return;
    try {
      for (const file of Array.from(files)) {
        const relative = path ? `${path}/${file.name}` : file.name;
        await client().uploadFile(workspace, relative, file);
      }
      setTick((value) => value + 1);
    } catch (err) {
      setError(String(err));
    }
  }

  function showInFileManager(path: string) {
    const native = (window as Window & { altairDesktop?: { fileMenu?: (p: string, ws?: string) => Promise<void> } }).altairDesktop;
    if (!native?.fileMenu) return;
    // Hand over the relative path plus the workspace, so the desktop side owns
    // resolution instead of each caller joining paths its own way.
    void native.fileMenu(path, workspacePath);
  }

  function isBinary(name: string) {
    return /\.(png|jpe?g|gif|webp|svg|pdf|zip|gz|tar|mp4|webm|mp3|wav|bin)$/i.test(name);
  }

  if (!open) return null;

  const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";

  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="files-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Workspace</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <select value={workspace} onChange={(event) => { onWorkspaceChange(event.target.value); setPath(""); }}>
          {workspaces.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select>
        <div className="files-path">
          <button className="ghost" onClick={() => { setPath(parent); }} disabled={!path}>↑</button>
          <code>/{path || ""}</code>
        </div>
        <div className="files-toolbar">
          <button onClick={() => void createEntry(false)}>+ File</button>
          <button onClick={() => void createEntry(true)}>+ Folder</button>
          <button onClick={() => uploadInput.current?.click()}>Upload</button>
          <input ref={uploadInput} type="file" multiple hidden onChange={(event) => { void upload(event.target.files); event.target.value = ""; }} />
        </div>
        {error && <div className="error">{error}</div>}
        <div className="files-list">
          {entries.map((entry) => (
            <button
              key={entry.path}
              className="file-row"
              onContextMenu={(event) => {
                event.preventDefault();
                showInFileManager(entry.path);
              }}
              onClick={() => {
                if (entry.is_dir) {
                  setPath(entry.path);
                } else if (isBinary(entry.name)) {
                  setPreview(null);
                  setBinary({ path: entry.path, url: client().rawUrl(workspace, entry.path) });
                } else {
                  setBinary(null);
                  void client().file(workspace, entry.path).then((file) => setPreview(file)).catch((err) => setError(String(err)));
                }
              }}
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
              <code onContextMenu={(event) => { event.preventDefault(); showInFileManager(preview.path); }}>{preview.path}</code>
              <div className="file-preview-actions">
                <button onClick={() => { onAttach(preview.path.split("/").pop() || "file", preview.content); setPreview(null); }}>Attach</button>
                <button onClick={() => setEditing(true)}>Edit</button>
                <button onClick={() => void renamePreview()}>Rename</button>
                <button onClick={() => void deletePreview()}>Delete</button>
              </div>
            </div>
            <pre>{preview.content.slice(0, 20000)}</pre>
          </div>
        )}
        {binary && (
          <div className="file-preview">
            <div className="file-preview-head">
              <code onContextMenu={(event) => { event.preventDefault(); showInFileManager(binary.path); }}>{binary.path}</code>
              <a className="button-link" href={binary.url} target="_blank" rel="noreferrer">Open</a>
            </div>
            {/\.(png|jpe?g|gif|webp|svg)$/i.test(binary.path)
              ? <img
                  className="binary-preview"
                  src={binary.url}
                  alt={binary.path}
                  onContextMenu={(event) => { event.preventDefault(); showInFileManager(binary.path); }}
                />
              : <div className="muted small">Binary file. Use Open to download.</div>}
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
