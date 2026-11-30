import { useMemo, useState } from "react";
import { client } from "@sirius/harness-ui";
import { lineDiff } from "./diff";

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
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const diff = useMemo(() => lineDiff(original, content), [original, content]);
  const changed = original !== content;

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

  return (
    <div className="file-editor">
      <div className="file-editor-head">
        <code>{path}</code>
        <div className="file-editor-actions">
          <button className="ghost" onClick={() => setShowDiff((value) => !value)}>{showDiff ? "Edit" : "Diff"}</button>
          <button onClick={onClose}>Close</button>
          <button className="primary" disabled={!changed || saving} onClick={() => void save()}>{saving ? "Saving…" : "Save"}</button>
        </div>
      </div>
      {error && <div className="error">{error}</div>}
      {showDiff ? (
        <div className="diff-view">
          {diff.map((line, index) => (
            <div key={index} className={`diff-line ${line.kind}`}>
              <span className="diff-sign">{line.kind === "add" ? "+" : line.kind === "del" ? "-" : " "}</span>
              <span>{line.text || " "}</span>
            </div>
          ))}
        </div>
      ) : (
        <textarea className="file-editor-text" value={content} onChange={(event) => setContent(event.target.value)} spellCheck={false} />
      )}
      <div className="file-editor-footer">{changed ? "Unsaved changes" : "Saved"} · {diff.filter((line) => line.kind !== "same").length} changed lines</div>
    </div>
  );
}
