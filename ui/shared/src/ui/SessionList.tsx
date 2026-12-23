import type { ReactNode } from "react";
import type { SessionSummary } from "../types";

export function SessionList({
  sessions,
  activeSession,
  query,
  onQueryChange,
  selectMode,
  onToggleSelectMode,
  selected,
  onSelectionChange,
  onSelectAll,
  onExportSelected,
  onDeleteSelected,
  extraBulkActions,
  renaming,
  renameText,
  onRenameTextChange,
  onRenameStart,
  onRenameCancel,
  onRenameSession,
  onOpenSession,
  onTogglePin,
  onExportSession,
  onDeleteSession,
  exportFormat,
  formatAge,
}: {
  sessions: SessionSummary[];
  activeSession?: string;
  query: string;
  onQueryChange: (value: string) => void;
  selectMode: boolean;
  onToggleSelectMode: () => void;
  selected: Set<string>;
  onSelectionChange: (next: Set<string>) => void;
  onSelectAll: () => void;
  onExportSelected: () => void;
  onDeleteSelected: () => void;
  extraBulkActions?: ReactNode;
  renaming: string | null;
  renameText: string;
  onRenameTextChange: (value: string) => void;
  onRenameStart: (session: SessionSummary) => void;
  onRenameCancel: () => void;
  onRenameSession: (id: string) => void;
  onOpenSession: (id: string) => void;
  onTogglePin: (session: SessionSummary) => void;
  onExportSession: (session: SessionSummary) => void;
  onDeleteSession: (session: SessionSummary) => void;
  exportFormat: string;
  formatAge: (updatedAt?: number) => string;
}) {
  const toggleSelected = (id: string, checked: boolean) => {
    const next = new Set(selected);
    if (checked) next.add(id); else next.delete(id);
    onSelectionChange(next);
  };
  return (
    <>
      <div className="sidebar-label">Sessions</div>
      <input
        className="session-search"
        value={query}
        onChange={(event) => onQueryChange(event.target.value)}
        placeholder="Search sessions…"
      />
      <div className="session-bulk">
        <button onClick={onToggleSelectMode}>{selectMode ? "Done" : "Select"}</button>
        {selectMode && <button onClick={onSelectAll}>Select all</button>}
        {selectMode && <button onClick={onExportSelected} disabled={!selected.size}>Export</button>}
        {selectMode && <button onClick={onDeleteSelected} disabled={!selected.size}>Delete</button>}
        {selectMode && extraBulkActions}
      </div>
      <div className="sessions">
        {sessions.map((item) => (
          <div key={item.id} className={`session-row ${item.id === activeSession ? "active" : ""} ${selected.has(item.id) ? "selected" : ""}`}>
            {selectMode && (
              <input
                type="checkbox"
                className="session-check"
                checked={selected.has(item.id)}
                onChange={(event) => toggleSelected(item.id, event.target.checked)}
              />
            )}
            {renaming === item.id ? (
              <input
                className="session-rename"
                autoFocus
                value={renameText}
                onChange={(event) => onRenameTextChange(event.target.value)}
                onBlur={() => onRenameSession(item.id)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") onRenameSession(item.id);
                  if (event.key === "Escape") onRenameCancel();
                }}
              />
            ) : (
              <button
                className="session-open"
                onClick={() => selectMode ? toggleSelected(item.id, !selected.has(item.id)) : onOpenSession(item.id)}
              >
                <span className="session-title">{item.title || item.id}</span>
                <span className="session-meta">{item.message_count ?? 0} msgs · {formatAge(item.updated_at)}</span>
                {item.snippet && <span className="session-snippet">{item.snippet}</span>}
              </button>
            )}
            <div className="session-actions">
              <button title={item.pinned ? "Unpin" : "Pin"} onClick={() => onTogglePin(item)}>{item.pinned ? "★" : "☆"}</button>
              <button title="Rename" onClick={() => onRenameStart(item)}>✎</button>
              <button title={`Download chat as ${exportFormat}`} onClick={() => onExportSession(item)}>⇩</button>
              <button title="Delete" onClick={() => onDeleteSession(item)}>×</button>
            </div>
          </div>
        ))}
        {!sessions.length && <div className="muted small">{query.trim() ? "No matching messages." : "No sessions yet."}</div>}
      </div>
    </>
  );
}
