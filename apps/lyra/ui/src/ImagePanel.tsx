import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";

type ImageFile = { path: string; url: string };

export function ImagePanel({ open, workspace, workspacePath, onClose }: {
  open: boolean;
  workspace: string;
  workspacePath: string;
  onClose: () => void;
}) {
  const [images, setImages] = useState<ImageFile[]>([]);
  const [selected, setSelected] = useState<ImageFile | null>(null);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    async function walk(path: string, depth: number): Promise<ImageFile[]> {
      const result = await client().files(workspace, path);
      const found: ImageFile[] = [];
      for (const entry of result.entries) {
        if (entry.is_dir) {
          if (depth > 0) found.push(...await walk(entry.path, depth - 1));
        } else if (/\.(png|jpe?g|gif|webp|svg)$/i.test(entry.name)) {
          found.push({ path: entry.path, url: client().rawUrl(workspace, entry.path) });
        }
      }
      return found;
    }
    void walk("", 3).then((found) => { if (!cancelled) setImages(found); });
    return () => { cancelled = true; };
  }, [open, workspace]);

  function fileMenu(path: string) {
    const native = (window as Window & { altairDesktop?: { fileMenu?: (p: string, ws?: string) => Promise<void> } }).altairDesktop;
    if (!native?.fileMenu) return;
    // Pass the workspace so the desktop side can resolve a relative path; the
    // menu used to degrade to "Copy path" only because it never received one.
    void native.fileMenu(path, workspacePath);
  }

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="images-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>Images</strong><button className="ghost" onClick={onClose}>Close</button></header>
        {!images.length && <div className="muted small">No images in this workspace.</div>}
        <div className="image-grid">
          {images.map((image) => (
            <button
              key={image.path}
              className={`image-card ${selected?.path === image.path ? "active" : ""}`}
              onClick={() => setSelected(image)}
              onContextMenu={(event) => { event.preventDefault(); fileMenu(image.path); }}
              title={image.path}
            >
              <img src={image.url} alt={image.path} loading="lazy" />
              <small>{image.path}</small>
            </button>
          ))}
        </div>
        {selected && (
          <div className="image-preview">
            <div className="file-preview-head">
              <code>{selected.path}</code>
              <button onClick={() => fileMenu(selected.path)}>Show in file manager</button>
            </div>
            <img src={selected.url} alt={selected.path} />
          </div>
        )}
      </aside>
    </div>
  );
}
