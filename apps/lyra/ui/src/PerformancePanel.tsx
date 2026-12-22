import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { BenchmarkEntry, BenchmarkRun, PerformanceHistory, TuneEntry } from "@sirius/harness-ui";

const tps = (value?: number) => (value ? `${value.toFixed(1)} tok/s` : "—");
const seconds = (value?: number) => (value ? `${value.toFixed(2)}s` : "—");
const settingsText = (settings?: Record<string, unknown>) =>
  settings
    ? Object.entries(settings)
        .map(([key, value]) => `${key}=${String(value)}`)
        .join(" · ")
    : "";

function benchmarkMeta(entry: BenchmarkEntry): string {
  return [
    entry.model,
    entry.quant,
    entry.n_ctx ? `${entry.n_ctx} ctx` : "",
    entry.slots ? `${entry.slots} slot(s)` : "",
    entry.gpu_layers !== undefined ? `${entry.gpu_layers} GPU layers` : "",
    entry.at,
  ]
    .filter(Boolean)
    .join(" · ");
}

function RunCard({ label, run }: { label: string; run?: BenchmarkRun }) {
  return (
    <div className="perf-card">
      <div className="perf-card-label">{label}</div>
      <div className="perf-metric"><strong>{tps(run?.prefill_tps)}</strong><span>prefill</span></div>
      <div className="perf-metric"><strong>{tps(run?.decode_tps)}</strong><span>decode</span></div>
      <div className="muted small">
        {run?.prompt_tokens ?? 0} prompt / {run?.completion_tokens ?? 0} completion · {seconds(run?.wall_s)}
      </div>
    </div>
  );
}

export function PerformancePanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [history, setHistory] = useState<PerformanceHistory | null>(null);
  const [tokens, setTokens] = useState(128);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  const refresh = useCallback(async () => {
    try {
      setHistory(await client().performanceHistory());
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    if (open) void refresh();
  }, [open, refresh]);

  async function run() {
    setBusy(true);
    setError("");
    setMessage("Running benchmark…");
    try {
      const entry = await client().runBenchmark(Math.max(16, Math.min(1024, tokens || 128)));
      setMessage(
        `Benchmarked ${entry.model ?? "current model"}: cold ${tps(entry.cold?.decode_tps)} decode, warm ${tps(entry.warm?.decode_tps)} decode.`,
      );
      await refresh();
    } catch (err) {
      setError(String(err));
      setMessage("");
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  const latest = history?.benchmarks[0];
  const latestTune = history?.tune[0];
  const best = latestTune?.best;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Performance</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <p className="muted small">
          Benchmark the active llama.cpp model and review recent cold/warm runs and tune results. Benchmarking needs
          the local model service healthy and no running chat.
        </p>
        <div className="setting-row">
          <span>Service / model</span>
          <strong className={history?.healthy ? "ok" : "warn"}>
            {history?.healthy ? "healthy" : "stopped"} · {history?.active || "—"}
          </strong>
        </div>
        {message && <div className="setting-note">{message}</div>}
        {error && <div className="error">{error}</div>}
        <div className="perf-controls">
          <label>
            <span>Token budget</span>
            <input
              type="number"
              min={16}
              max={1024}
              value={tokens}
              onChange={(event) => setTokens(Number(event.target.value))}
            />
          </label>
          <button className="primary" onClick={() => void run()} disabled={busy || !history?.healthy}>
            {busy ? "Benchmarking…" : "Run benchmark"}
          </button>
          <button onClick={() => void refresh()} disabled={busy}>Refresh</button>
        </div>
        {latest && (
          <div className="perf-grid">
            <RunCard label="Cold" run={latest.cold} />
            <RunCard label="Warm" run={latest.warm} />
          </div>
        )}
        {latest && <div className="setting-note">{benchmarkMeta(latest)}</div>}

        <h3>Recent benchmarks</h3>
        {history?.benchmarks.slice(0, 10).map((entry, index) => (
          <div className="tool-entry" key={`bench-${entry.at ?? index}-${index}`}>
            <div className="tool-entry-head">
              <strong>{entry.model || "unknown model"}</strong>
              <span className="muted small">{entry.at ?? ""}</span>
            </div>
            <div className="muted small">{benchmarkMeta(entry)}</div>
            <div className="perf-line">
              cold {tps(entry.cold?.prefill_tps)} prefill · {tps(entry.cold?.decode_tps)} decode ·{" "}
              warm {tps(entry.warm?.prefill_tps)} prefill · {tps(entry.warm?.decode_tps)} decode
            </div>
          </div>
        ))}
        {!history?.benchmarks.length && <div className="muted small">No benchmark history yet.</div>}

        <h3>Latest tune</h3>
        {latestTune ? (
          <div className="tool-entry">
            <div className="tool-entry-head">
              <strong>{latestTune.round || "tune"}</strong>
              <span className="muted small">{latestTune.at ?? ""}</span>
            </div>
            {settingsText(best ?? latestTune.settings) && (
              <div className="muted small">{settingsText(best ?? latestTune.settings)}</div>
            )}
            {latestTune.run && (
              <div className="perf-line">
                {tps(latestTune.run.prefill_tps)} prefill · {tps(latestTune.run.decode_tps)} decode
              </div>
            )}
          </div>
        ) : (
          <div className="muted small">No tune history yet.</div>
        )}
        {history?.tune.length ? (
          <details>
            <summary>Recent tune rounds ({Math.min(history.tune.length, 20)})</summary>
            {history.tune.slice(0, 20).map((entry: TuneEntry, index) => (
              <div className="perf-tune-row" key={`tune-${entry.at ?? index}-${index}`}>
                <strong>{entry.round || "round"}</strong>
                <span>{settingsText(entry.settings)}</span>
                <span>{entry.at}</span>
              </div>
            ))}
          </details>
        ) : null}
      </aside>
    </div>
  );
}
