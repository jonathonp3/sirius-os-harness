import { useEffect, useRef, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { LocalRuntime } from "@sirius/harness-ui";

type LocalModel = { name: string; alias: string; path: string; size: number; selected: boolean };
type CatalogRepo = { id: string; downloads?: number; likes?: number; pipeline_tag?: string };
type CatalogFile = { name: string; size: number; sha256?: string };
type Download = { state?: string; file?: string; downloaded?: number; total?: number; error?: string };

const humanSize = (bytes: number) => {
  if (!bytes) return "unknown size";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
};

const CONFIRM_SECONDS = 8;

export function ModelSettings({ onChanged }: { onChanged?: () => void }) {
  const [models, setModels] = useState<LocalModel[]>([]);
  const [pending, setPending] = useState<LocalModel | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [countdown, setCountdown] = useState(CONFIRM_SECONDS);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [query, setQuery] = useState("");
  const [repos, setRepos] = useState<CatalogRepo[]>([]);
  const [repo, setRepo] = useState("");
  const [files, setFiles] = useState<CatalogFile[]>([]);
  const [catalogBusy, setCatalogBusy] = useState(false);
  const [download, setDownload] = useState<Download>({});
  const [cancelling, setCancelling] = useState(false);
  const [runtime, setRuntime] = useState<LocalRuntime | null>(null);
  const [runtimeBusy, setRuntimeBusy] = useState<"start" | "stop" | "refresh" | null>(null);
  const [runtimeError, setRuntimeError] = useState("");
  const poll = useRef<number | null>(null);

  async function loadModels() {
    try {
      const data = await client().localModels();
      setModels(data.models ?? []);
      onChanged?.();
    } catch (error) {
      setMessage(String(error));
    }
  }

  async function loadRuntime() {
    try {
      setRuntime(await client().localRuntime());
      setRuntimeError("");
    } catch (error) {
      setRuntimeError(String(error));
    }
  }

  async function runtimeAction(action: "start" | "stop") {
    if (action === "stop" && !window.confirm("Stop llama-server? Chats will fail until it is started again.")) return;
    setRuntimeBusy(action);
    setMessage(action === "start" ? "Starting llama-server…" : "Stopping llama-server…");
    try {
      await client().localRuntimeAction(action);
      await loadRuntime();
      setMessage(action === "start" ? "llama-server started." : "llama-server stopped.");
      onChanged?.();
    } catch (error) {
      setMessage(String(error));
    } finally {
      setRuntimeBusy(null);
    }
  }

  // Renaming keeps the extension so a .gguf stays a .gguf and llama.cpp still
  // recognises it. The server does the same, but the prompt shows the stem so
  // the user is not asked to retype ".gguf".
  async function renameModel(model: LocalModel) {
    const stem = model.name.replace(/\.[^.]+$/, "");
    const entered = window.prompt("Rename model", stem);
    if (entered === null) return;
    const name = entered.trim();
    if (!name) return;
    try {
      await client().renameLocalModel(model.path, name);
      setMessage(`Renamed to ${name}`);
      // Re-read from the server rather than patching local state, so the list
      // always reflects what is actually on disk.
      await loadModels();
    } catch (error) {
      setMessage(String(error));
    }
  }

  async function deleteModel(model: LocalModel) {
    if (!window.confirm(`Delete ${model.path}?\n\nThis removes the file from disk and cannot be undone.`)) return;
    try {
      await client().deleteLocalModel(model.path);
      setMessage("Model deleted");
      await loadModels();
    } catch (error) {
      setMessage(String(error));
    }
  }

  useEffect(() => {
    void loadModels();
    void client().catalogStatus().then((next) => {
      if (next.state === "downloading") {
        setDownload(next);
        setCatalogBusy(true);
        startPolling();
      }
    }).catch(() => { /* status is optional while opening the panel */ });
    return () => { if (poll.current) window.clearInterval(poll.current); };
  }, []);

  useEffect(() => {
    void loadRuntime();
    const timer = window.setInterval(() => { void loadRuntime(); }, 5000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!dialogOpen || busy) return;
    setCountdown(CONFIRM_SECONDS);
    const timer = window.setInterval(() => {
      setCountdown((current) => {
        if (current <= 1) {
          window.clearInterval(timer);
          setDialogOpen(false);
          setPending(null);
          return 0;
        }
        return current - 1;
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [dialogOpen, busy]);

  function choose(model: LocalModel) {
    if (model.selected) return;
    setPending(model);
    setDialogOpen(true);
    setMessage("");
  }

  async function saveAndRestart() {
    if (!pending) return;
    setBusy(true);
    setMessage("Saving model and restarting llama-server… this can take up to two minutes.");
    try {
      await client().selectLocalModel(pending.path);
      const native = (window as Window & {
        altairDesktop?: { saveModel?: (model: string) => Promise<unknown> };
      }).altairDesktop;
      if (native?.saveModel) {
        await native.saveModel(pending.alias);
      } else {
        await client().restart();
      }
      setDialogOpen(false);
      setPending(null);
      setMessage("Saved. Reloading Lyra…");
      window.setTimeout(() => window.location.reload(), 1200);
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function search() {
    const value = query.trim();
    if (!value) return;
    setCatalogBusy(true);
    setFiles([]);
    setRepo("");
    setMessage("");
    try {
      const data = await client().catalogSearch(value);
      setRepos(data.results ?? []);
      if (!(data.results ?? []).length) setMessage("No GGUF repositories found.");
    } catch (error) {
      setMessage(String(error));
    } finally {
      setCatalogBusy(false);
    }
  }

  async function showFiles(value: string) {
    setRepo(value);
    setFiles([]);
    setCatalogBusy(true);
    setMessage("");
    try {
      const data = await client().catalogFiles(value);
      setFiles(data.files ?? []);
      if (!(data.files ?? []).length) setMessage("No GGUF files in this repository.");
    } catch (error) {
      setMessage(String(error));
    } finally {
      setCatalogBusy(false);
    }
  }

  async function install(file: CatalogFile) {
    if (!repo) return;
    if (!window.confirm(`Download and install "${file.name}"?\n\nRepo: ${repo}\nSize: ${humanSize(file.size)}\n\nIt will not be loaded automatically.`)) return;
    setCatalogBusy(true);
    setMessage("Starting download…");
    try {
      await client().catalogInstall(repo, file.name);
      setMessage("Download started.");
      startPolling();
    } catch (error) {
      setMessage(String(error));
      setCatalogBusy(false);
    }
  }

  async function cancelDownload() {
    setCancelling(true);
    setMessage("Cancelling download…");
    try {
      await client().catalogCancel();
      if (poll.current) {
        window.clearInterval(poll.current);
        poll.current = null;
      }
      setCatalogBusy(false);
      setDownload((current) => ({ ...current, state: "cancelled" }));
      setMessage("Download cancelled.");
    } catch (error) {
      setMessage(String(error));
    } finally {
      setCancelling(false);
    }
  }

  function startPolling() {
    if (poll.current) window.clearInterval(poll.current);
    poll.current = window.setInterval(() => {
      void client().catalogStatus().then((next) => {
        setDownload(next);
        if (next.state !== "downloading") {
          if (poll.current) window.clearInterval(poll.current);
          poll.current = null;
          setCatalogBusy(false);
          if (next.state === "complete") {
            setMessage("Installed. It is now available in the model list.");
            void loadModels();
          }
        }
      }).catch((error) => {
        setMessage(String(error));
        if (poll.current) window.clearInterval(poll.current);
        poll.current = null;
        setCatalogBusy(false);
      });
    }, 1000);
  }

  const percent = download.total ? Math.min(100, Math.round(((download.downloaded ?? 0) / download.total) * 100)) : 0;
  const activeModel = models.find((model) => model.selected);
  const otherModels = models.filter((model) => !model.selected);
  const totalBytes = models.reduce((sum, model) => sum + (model.size || 0), 0);
  const selectedRuntime = runtime?.selected as {
    alias?: string;
    name?: string;
    ctx_size?: number;
  } | undefined;
  const runtimeModel = runtime?.active || selectedRuntime?.alias || selectedRuntime?.name || "—";
  const runtimeContext = runtime?.n_ctx ?? selectedRuntime?.ctx_size;
  const tune = runtime?.tune as {
    at?: string;
    best?: Record<string, unknown>;
    settings?: Record<string, unknown>;
  } | null | undefined;
  const tuneSettings = tune?.best ?? tune?.settings;
  const tuneSummary = tuneSettings
    ? Object.entries(tuneSettings).map(([key, value]) => `${key}=${String(value)}`).join(", ")
    : "";

  return (
    <>
      <section>
        <h3>Models</h3>
        <div className="model-list">
          {activeModel && (
            <div className="model-row selected">
              <span>
                <strong>{activeModel.alias}</strong>
                <small className="muted">{humanSize(activeModel.size)} · {activeModel.path}</small>
              </span>
              <span className="active-label">ACTIVE</span>
              <span className="model-actions">
                <button className="ghost" onClick={() => void renameModel(activeModel)}>Rename</button>
                <button className="ghost" onClick={() => void deleteModel(activeModel)}>Delete</button>
              </span>
            </div>
          )}
          <div className="models-total">{models.length} model(s) · {humanSize(totalBytes)} total</div>
          {otherModels.length > 0 && activeModel && <div className="model-subhead">Other installed models</div>}
          {otherModels.map((model) => (
            <div className={`model-row ${model.selected ? "selected" : ""}`} key={model.path}>
              <label className="model-row-label">
                <span>
                  <strong>{model.alias}</strong>
                  <small className="muted">{humanSize(model.size)} · {model.name}</small>
                </span>
                <input
                  type="radio"
                  name="lyra-model"
                  checked={model.selected}
                  onChange={() => choose(model)}
                />
              </label>
              <span className="model-actions">
                <button className="ghost" onClick={() => void renameModel(model)}>Rename</button>
                <button className="ghost" onClick={() => void deleteModel(model)}>Delete</button>
              </span>
            </div>
          ))}
          {!models.length && <div className="muted small">No llama.cpp models installed.</div>}
        </div>
        <div className="setting-note">Selecting a model opens an 8-second confirmation. Save and restart applies it to llama-server and Lyra.</div>
      </section>

      <section>
        <h3>Local runtime</h3>
        {runtimeError && <div className="error">{runtimeError}</div>}
        <div className="setting-row">
          <span>Service</span>
          <strong className={runtime?.healthy ? "ok" : "warn"}>
            {!runtime ? "Checking…" : runtime.healthy ? "Healthy" : "Stopped"}
          </strong>
        </div>
        <div className="setting-row"><span>Active model</span><code>{runtimeModel}</code></div>
        <div className="setting-row"><span>Context</span><code>{runtimeContext ? `${runtimeContext} tokens` : "—"}</code></div>
        <div className="setting-row"><span>Quantization</span><code>{runtime?.quant ?? "—"}</code></div>
        <div className="setting-row"><span>Slots</span><code>{runtime?.slots ?? "—"}</code></div>
        <div className="setting-row">
          <span>Vision</span>
          <code>{runtime?.vision ? runtime.projector ?? "available" : "no projector"}</code>
        </div>
        {tuneSummary && (
          <div className="setting-note">
            Last tune: {tuneSummary}{tune?.at ? ` · ${tune.at}` : ""}
          </div>
        )}
        <div className="action-row">
          <button
            onClick={() => {
              setRuntimeBusy("refresh");
              void loadRuntime().finally(() => setRuntimeBusy(null));
            }}
            disabled={runtimeBusy !== null}
          >
            {runtimeBusy === "refresh" ? "Refreshing…" : "Refresh"}
          </button>
          <button
            onClick={() => void runtimeAction("start")}
            disabled={runtimeBusy !== null || !runtime || runtime.healthy}
          >
            {runtimeBusy === "start" ? "Starting…" : "Start"}
          </button>
          <button
            onClick={() => void runtimeAction("stop")}
            disabled={runtimeBusy !== null || !runtime?.healthy}
          >
            {runtimeBusy === "stop" ? "Stopping…" : "Stop"}
          </button>
        </div>
      </section>

      <section>
        <h3>Hugging Face</h3>
        <div className="model-search-row">
          <input
            type="search"
            placeholder="Search GGUF models…"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter") void search(); }}
          />
          <button onClick={() => void search()} disabled={catalogBusy || !query.trim()}>Search</button>
        </div>
        {repos.map((item) => (
          <div className="catalog-row" key={item.id}>
            <span><strong>{item.id}</strong><small className="muted">{item.downloads ?? 0} downloads{item.pipeline_tag ? ` · ${item.pipeline_tag}` : ""}</small></span>
            <button onClick={() => void showFiles(item.id)} disabled={catalogBusy}>Files</button>
          </div>
        ))}
        {repo && <div className="setting-note">Repository: <code>{repo}</code></div>}
        {files.map((file) => (
          <div className="catalog-row" key={file.name}>
            <span><strong>{file.name}</strong><small className="muted">{humanSize(file.size)}{file.sha256 ? " · SHA-256" : ""}</small></span>
            <button onClick={() => void install(file)} disabled={catalogBusy}>Install</button>
          </div>
        ))}
        {download.state && download.state !== "idle" && (
          <div className="model-download">
            <div className="muted small">
              {download.state === "downloading"
                ? `${download.file ?? "Downloading"} · ${humanSize(download.downloaded ?? 0)} / ${humanSize(download.total ?? 0)} (${percent}%)`
                : download.state === "complete"
                  ? `Installed ${download.file ?? "model"}.`
                  : download.state === "cancelled"
                    ? "Download cancelled."
                    : `Download failed: ${download.error ?? "unknown error"}`}
            </div>
            <progress max={100} value={percent} />
            {download.state === "downloading" && (
              <div className="action-row">
                <button className="ghost" onClick={() => void cancelDownload()} disabled={cancelling}>
                  {cancelling ? "Cancelling…" : "Cancel download"}
                </button>
              </div>
            )}
          </div>
        )}
        {message && <div className="setting-note">{message}</div>}
      </section>

      {dialogOpen && pending && (
        <div className="model-dialog-scrim" onClick={() => { if (!busy) { setDialogOpen(false); setPending(null); } }}>
          <div className="model-dialog" onClick={(event) => event.stopPropagation()}>
            <h3>Change model?</h3>
            <p>Switch <strong>{pending.alias}</strong> ({humanSize(pending.size)}) and restart llama-server?</p>
            <p className="muted small">This dialog closes in {countdown}s. The model server can take up to two minutes to become healthy.</p>
            {message && <div className="setting-note">{message}</div>}
            <div className="action-row">
              <button onClick={() => { setDialogOpen(false); setPending(null); }} disabled={busy}>Cancel</button>
              <button className="primary" onClick={() => void saveAndRestart()} disabled={busy}>
                {busy ? "Saving…" : "Save and restart"}
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
