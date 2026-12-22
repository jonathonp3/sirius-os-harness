import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { ModelCompareResult, ModelCompareSide } from "@sirius/harness-ui";

type LocalModel = {
  name: string;
  alias: string;
  path: string;
  size: number;
  selected: boolean;
  quant?: string;
};

const humanSize = (bytes: number) => {
  if (!bytes) return "unknown size";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
};

function Side({ side }: { side: ModelCompareSide }) {
  return (
    <section className="compare-column">
      <header>
        <strong>{side.alias}</strong>
        <div className="muted small">
          {side.quant || "unknown quant"} · {humanSize(side.size)} · {side.architecture || "unknown arch"}
        </div>
        <div className="muted small">
          {side.prompt_tokens ?? "?"} prompt / {side.completion_tokens ?? "?"} completion ·{" "}
          {(side.wall_ms / 1000).toFixed(2)}s
        </div>
      </header>
      <div className="compare-text">{side.content || "(empty response)"}</div>
    </section>
  );
}

export function ModelComparePanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [models, setModels] = useState<LocalModel[]>([]);
  const [left, setLeft] = useState("");
  const [right, setRight] = useState("");
  const [prompt, setPrompt] = useState("");
  const [maxTokens, setMaxTokens] = useState(512);
  const [result, setResult] = useState<ModelCompareResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  useEffect(() => {
    if (!open) return;
    setError("");
    setMessage("");
    client().localModels()
      .then((data) => {
        const next = data.models ?? [];
        setModels(next);
        const selected = next.find((model) => model.selected) ?? next[0];
        const other = next.find((model) => model.path !== selected?.path) ?? next[1];
        setLeft(selected?.path ?? "");
        setRight(other?.path ?? "");
      })
      .catch((err) => setError(String(err)));
  }, [open]);

  async function run() {
    if (!left || !right) {
      setError("Choose two local models.");
      return;
    }
    if (left === right) {
      setError("Choose two different models.");
      return;
    }
    if (!prompt.trim()) {
      setError("Write a prompt first.");
      return;
    }
    if (!window.confirm(
      "Compare models?\n\nThe local llama-server will be restarted for each model, then restored to the originally selected model. Do not send chats while this runs.",
    )) return;
    setBusy(true);
    setError("");
    setMessage("Comparing models; llama-server is restarting for each run…");
    setResult(null);
    try {
      const next = await client().compareModels(left, right, prompt, maxTokens);
      setResult(next);
      setMessage(
        next.original_restored
          ? "Comparison complete. Original model selection restored."
          : "Comparison complete, but the original model selection could not be restored.",
      );
      if (next.restore_error) setError(next.restore_error);
    } catch (err) {
      setError(String(err));
      setMessage("");
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  return (
    <div className="compare-scrim" onClick={busy ? undefined : onClose}>
      <aside className="compare-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Compare local models</strong>
          <button className="ghost" onClick={onClose} disabled={busy}>Close</button>
        </header>
        <div className="muted small">
          The same prompt runs on each model sequentially. Local llama.cpp is restarted for each run, and the
          originally selected model is restored afterward.
        </div>
        <div className="model-compare-controls">
          <label>
            <span>Left model</span>
            <select value={left} onChange={(event) => setLeft(event.target.value)} disabled={busy}>
              {models.map((model) => (
                <option key={model.path} value={model.path}>{model.alias}</option>
              ))}
            </select>
          </label>
          <label>
            <span>Right model</span>
            <select value={right} onChange={(event) => setRight(event.target.value)} disabled={busy}>
              {models.map((model) => (
                <option key={model.path} value={model.path}>{model.alias}</option>
              ))}
            </select>
          </label>
          <label>
            <span>Max tokens</span>
            <input
              type="number"
              min={16}
              max={4096}
              value={maxTokens}
              onChange={(event) => setMaxTokens(Number(event.target.value))}
              disabled={busy}
            />
          </label>
        </div>
        <textarea
          className="model-compare-prompt"
          rows={3}
          value={prompt}
          onChange={(event) => setPrompt(event.target.value)}
          placeholder="Prompt to send to both models…"
          disabled={busy}
        />
        <div className="action-row">
          <button className="primary" onClick={() => void run()} disabled={busy || models.length < 2}>
            {busy ? "Comparing…" : "Run comparison"}
          </button>
        </div>
        {message && <div className="setting-note">{message}</div>}
        {error && <div className="error">{error}</div>}
        {models.length < 2 && <div className="setting-note">Install at least two local models to compare.</div>}
        {result && (
          <div className="compare-grid">
            <Side side={result.left} />
            <Side side={result.right} />
          </div>
        )}
      </aside>
    </div>
  );
}
