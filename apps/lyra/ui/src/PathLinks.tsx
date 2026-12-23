import { findPaths, isImagePath } from "@sirius/harness-ui";

/**
 * Render the file paths mentioned in agent output as clickable chips.
 *
 * Photocraft writes to ~/Pictures, which is outside the workspace, so the
 * desktop bridge resolves absolute and `~/` paths as well as relative ones.
 * Right-click offers the same menu as the file browser.
 */
export function PathLinks({ text, onOpen, onMenu }: {
  text: string;
  onOpen: (path: string) => void;
  onMenu: (path: string) => void;
}) {
  const hits = findPaths(text);
  if (hits.length === 0) return null;
  return (
    <div className="path-links">
      {hits.map((hit) => (
        <button
          key={hit.path}
          className="path-link"
          title={`Open ${hit.path}`}
          onClick={() => onOpen(hit.path)}
          onContextMenu={(event) => { event.preventDefault(); onMenu(hit.path); }}
        >
          <span aria-hidden>{isImagePath(hit.path) ? "🖼" : "📄"}</span>
          {hit.path.split("/").pop() || hit.path}
        </button>
      ))}
    </div>
  );
}
