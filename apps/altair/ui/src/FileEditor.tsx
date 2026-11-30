import { useMemo, useState } from "react";
import { client } from "@sirius/harness-ui";
import { lineDiff } from "./diff";
import type { DiffLine } from "./diff";

type Hunk = { before: string; after: string };

function buildHunks(lines: DiffLine[]): Hunk[] {
  const hunks: Hunk[] = [];
  let before: string[] = [];
  let after: string[] = [];
  const flush = () => {
    if (before.length || after.length) hunks.push({ before: before.join("\n"), after: after.join("\n") });
    before = [];
    after = [];
  };
  for (const line of lines) {
    if (line.kind === "same") flush();
    if (line.kind === "del") before.push(line.text);
    if (line.kind === "add") after.push(line.text);
  }
  flush();
  return hunks;
}

export function FileEditor({
  workspace,
  path,
  initial,
  onClose,
  onSaved,
}: {
  workspace: string;
  path: string;
  initial: string;
  onClose: () => void;
  onSaved: (content: string) => void;
}) {
  const [original, setOriginal] = useState(initial);
  const [content, setContent] = useState(initial);
  const [showDiff, setShowDiff] = useState(false);
  const [split, setSplit] = useState(false);
  const [dismissed, setDismissed] = useState<Set<string>>(new Set());
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const diff = useMemo(() => lineDiff(original, content), [original, content]);
  const hunks = useMemo(() => buildHunks(diff).filter((hunk) => !dismissed.has(`${hunk.before}→${hunk.after}`)), [diff, dismissed]);
  const changed = original !== content;
  const splitRows = diff.map((line) => ({
    left: line.kind === "add" ? null : line,
    right: line.kind === "del" ? null : line,
  }));

  async function save() {
    setSaving(true);
    setError("");
    try {
      await client().writeFile(workspace, path, content);
      setOriginal(content);
      onSaved(content);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function reject(hunk: Hunk) {
    if (!hunk.after) return;
    setContent((value) => value.replace(hunk.after, hunk.before));
    setDismissed((value) => new Set(value).add(`${hunk.before}→${hunk.after}`));
  }

  function accept(hunk: Hunk) {
    setDismissed((value) => new Set(value).add(`${hunk.before}→${hunk.after}`));
  }

  return (
    <div className="file-editor">
      <div className="file-editor-head">
        <code>{path}</code>
        <div className="file-editor-actions">
          <button className="ghost" onClick={() => setShowDiff((value) => !value)}>{showDiff ? "Edit" : "Diff"}</button>
          {showDiff && <button className="ghost" onClick={() => setSplit((value) => !value)}>{split ? "Unified" : "Split"}</button>}
          <button onClick={onClose}>Close</button>
          <button className="primary" disabled={!changed || saving} onClick={() => void save()}>{saving ? "Saving…" : "Save"}</button>
        </div>
      </div>
      {error && <div className="error">{error}</div>}
      {showDiff ? (
        <>
          {split ? (
            <div className="diff-split">
              <div className="diff-column">
                {splitRows.map((row, index) => (
                  <div key={index} className={`diff-line ${row.left?.kind ?? "empty"}`}>
                    <span className="diff-sign">{row.left ? (row.left.kind === "del" ? "-" : " ") : " "}</span>
                    <span>{row.left?.text ?? " "}</span>
                  </div>
                ))}
              </div>
              <div className="diff-column">
                {splitRows.map((row, index) => (
                  <div key={index} className={`diff-line ${row.right?.kind ?? "empty"}`}>
                    <span className="diff-sign">{row.right ? (row.right.kind === "add" ? "+" : " ") : " "}</span>
                    <span>{row.right?.text ?? " "}</span>
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="diff-view">
              {diff.map((line, index) => (
                <div key={index} className={`diff-line ${line.kind}`}>
                  <span className="diff-sign">{line.kind === "add" ? "+" : line.kind === "del" ? "-" : " "}</span>
                  <span>{line.text || " "}</span>
                </div>
              ))}
            </div>
          )}
          <div className="hunks">
            {hunks.map((hunk, index) => (
              <div className="hunk" key={`${hunk.before}-${hunk.after}-${index}`}>
                <div className="hunk-head">Hunk {index + 1}</div>
                <div className="hunk-actions">
                  <button onClick={() => void reject(hunk)}>Reject</button>
                  <button className="primary" onClick={() => accept(hunk)}>Accept</button>
                </div>
              </div>
            ))}
            {!hunks.length && <div className="muted small">No pending hunks.</div>}
          </div>
        </>
      ) : (
        <textarea className="file-editor-text" value={content} onChange={(event) => setContent(event.target.value)} spellCheck={false} />
      )}
      <div className="file-editor-footer">{changed ? "Unsaved changes" : "Saved"} · {diff.filter((line) => line.kind !== "same").length} changed lines</div>
    </div>
  );
}
