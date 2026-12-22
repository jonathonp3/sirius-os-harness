import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { SessionDetail, SessionMessage } from "@sirius/harness-ui";

function roleLabel(role: string): string {
  if (role === "assistant") return "Assistant";
  if (role === "user") return "User";
  if (role === "tool") return "Tool";
  return role;
}

function SessionColumn({ detail }: { detail: SessionDetail }) {
  const messages = detail.messages.filter((message) => message.role !== "system");
  const summary = detail.session;
  return (
    <section className="compare-column">
      <header>
        <strong>{summary.title || summary.id}</strong>
        <div className="muted small">
          {summary.model || "unknown model"} · {summary.workspace_name || summary.workspace || "workspace"} ·{" "}
          {messages.length} message(s)
        </div>
      </header>
      {messages.map((message, index) => (
        <article className={`compare-message ${message.role}`} key={`${message.role}-${index}`}>
          <div className="compare-role">{roleLabel(message.role)}</div>
          <div className="compare-text">{message.content ?? ""}</div>
        </article>
      ))}
      {!messages.length && <div className="muted small">No messages in this chat.</div>}
    </section>
  );
}

export function SessionComparePanel({
  open,
  leftId,
  rightId,
  onClose,
}: {
  open: boolean;
  leftId?: string;
  rightId?: string;
  onClose: () => void;
}) {
  const [left, setLeft] = useState<SessionDetail | null>(null);
  const [right, setRight] = useState<SessionDetail | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!open || !leftId || !rightId) return;
    let cancelled = false;
    setError("");
    setLeft(null);
    setRight(null);
    setLoading(true);
    Promise.all([client().session(leftId), client().session(rightId)])
      .then(([leftDetail, rightDetail]) => {
        if (cancelled) return;
        setLeft(leftDetail);
        setRight(rightDetail);
      })
      .catch((err) => {
        if (!cancelled) setError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, leftId, rightId]);

  if (!open) return null;
  return (
    <div className="compare-scrim" onClick={onClose}>
      <aside className="compare-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Compare chats</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <div className="muted small">Messages are shown in order; the two columns scroll independently.</div>
        {error && <div className="error">{error}</div>}
        {loading && <div className="muted small">Loading chats…</div>}
        <div className="compare-grid">
          {left && <SessionColumn detail={left} />}
          {right && <SessionColumn detail={right} />}
        </div>
      </aside>
    </div>
  );
}
