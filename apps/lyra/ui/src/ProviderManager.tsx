import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { DiscoveredModel, ManagedModel, ManagedProvider, ProviderTestResult } from "@sirius/harness-ui";

type Draft = {
  id: string;
  display_name: string;
  base_url: string;
  api: string;
  key: string;
  models: string;
};

type ModelLine = ManagedModel;

const emptyDraft = (): Draft => ({
  id: "",
  display_name: "",
  base_url: "https://",
  api: "openai-completions",
  key: "",
  models: "",
});

function parseModels(value: string): ModelLine[] {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [id, name, context, max] = line.split("|").map((part) => part.trim());
      return {
        id,
        name: name || id,
        context_window: context ? Number(context) || undefined : undefined,
        max_tokens: max ? Number(max) || undefined : undefined,
      };
    })
    .filter((model) => model.id);
}

function matchesQuery(model: DiscoveredModel, query: string): boolean {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return true;
  const haystack = `${model.id} ${model.name}`.toLowerCase();
  return terms.every((term) => haystack.includes(term));
}

function modelLines(models: ModelLine[]): string {
  return models
    .map((model) => [model.id, model.name, model.context_window ?? "", model.max_tokens ?? ""].join(" | "))
    .join("\n");
}

export function ProviderManager({ onChanged }: { onChanged?: () => void }) {
  const [providers, setProviders] = useState<ManagedProvider[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [discovering, setDiscovering] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<ProviderTestResult | null>(null);
  const [draggedProvider, setDraggedProvider] = useState<number | null>(null);
  const [draggedModel, setDraggedModel] = useState<number | null>(null);
  const [discovered, setDiscovered] = useState<DiscoveredModel[]>([]);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [modelQuery, setModelQuery] = useState("");

  async function load() {
    try {
      setProviders(await client().managedProviders());
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  useEffect(() => { void load(); }, []);

  async function persistOrder(next: ManagedProvider[]) {
    setProviders(next);
    try {
      await client().saveManagedOrder(next.map((provider) => ({
        id: provider.id,
        models: provider.models.map((model) => model.id),
      })));
    } catch (err) {
      setError(String(err));
    }
  }

  function moveProvider(from: number, to: number) {
    if (from === to) return;
    const next = [...providers];
    const [item] = next.splice(from, 1);
    next.splice(to, 0, item);
    void persistOrder(next);
  }

  function moveModel(from: number, to: number) {
    if (!draft || from === to) return;
    const items = parseModels(draft.models);
    const [item] = items.splice(from, 1);
    items.splice(to, 0, item);
    setDraft({ ...draft, models: modelLines(items) });
  }

  function edit(provider: ManagedProvider) {
    setDraft({
      id: provider.id,
      display_name: provider.display_name,
      base_url: provider.base_url,
      api: provider.api,
      key: "",
      models: modelLines(provider.models),
    });
    setDiscovered([]);
    setPicked(new Set());
    setModelQuery("");
    setError("");
    setTestResult(null);
  }

  async function save() {
    if (!draft) return;
    const models = parseModels(draft.models);
    for (const model of discovered) {
      const present = models.some((item) => item.id === model.id);
      if (picked.has(model.id) && !present) {
        models.push({ id: model.id, name: model.name || model.id, context_window: model.context_window, max_tokens: model.max_tokens });
      } else if (!picked.has(model.id) && present) {
        const index = models.findIndex((item) => item.id === model.id);
        if (index >= 0) models.splice(index, 1);
      }
    }
    if (!draft.id.trim() || !draft.base_url.trim() || !models.length) {
      setError("Provider ID, base URL, and at least one model are required.");
      return;
    }
    setSaving(true);
    try {
      const next = await client().saveManagedProvider({
        id: draft.id.trim().toLowerCase(),
        display_name: draft.display_name.trim() || draft.id.trim(),
        base_url: draft.base_url.trim(),
        api: draft.api,
        key: draft.key.trim() || undefined,
        models,
      });
      setProviders(next);
      setDraft(null);
      setDiscovered([]);
      setError("");
      setTestResult(null);
      onChanged?.();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  async function discover() {
    if (!draft) return;
    setDiscovering(true);
    setTestResult(null);
    try {
      const found = await client().discoverManagedModels(
        draft.base_url,
        draft.key.trim() || undefined,
        draft.id.trim() || undefined,
      );
      const currentIds = new Set(parseModels(draft.models).map((model) => model.id));
      const previous = new Set(picked);
      setDiscovered(found);
      setPicked(new Set(found.filter((model) => currentIds.has(model.id) || previous.has(model.id)).map((model) => model.id)));
      setError("");
    } catch (err) {
      setError(String(err));
    } finally {
      setDiscovering(false);
    }
  }

  async function testDraft() {
    if (!draft) return;
    const models = parseModels(draft.models);
    if (!draft.base_url.trim() || !models.length) {
      setError("Base URL and at least one model are required to test the provider.");
      return;
    }
    setTesting(true);
    setError("");
    setTestResult(null);
    try {
      const result = await client().testProvider({
        provider: draft.id.trim() || undefined,
        endpoint: draft.base_url.trim(),
        model: models[0].id,
        key: draft.key.trim() || undefined,
      });
      setTestResult(result);
    } catch (err) {
      setError(String(err));
    } finally {
      setTesting(false);
    }
  }

  function applyDiscovered() {
    if (!draft) return;
    const current = new Map(parseModels(draft.models).map((model) => [model.id, model]));
    for (const model of discovered) {
      if (!picked.has(model.id)) continue;
      current.set(model.id, {
        id: model.id,
        name: model.name || model.id,
        context_window: model.context_window,
        max_tokens: model.max_tokens,
      });
    }
    setDraft({ ...draft, models: modelLines([...current.values()]) });
    setDiscovered([]);
    setPicked(new Set());
  }

  async function remove(id: string) {
    if (!window.confirm(`Remove provider “${id}” and its models?`)) return;
    try {
      await client().deleteManagedProvider(id);
      await load();
      onChanged?.();
    } catch (err) {
      setError(String(err));
    }
  }

  return (
    <section>
      <h3>Model providers</h3>
      <div className="setting-note">
        Drag providers and models to order them. Keys are stored in the desktop keychain, not in models.json.
      </div>
      {providers.map((provider, index) => (
        <div
          className={`setting-row provider-row ${draggedProvider === index ? "dragging" : ""}`}
          key={provider.id}
          draggable
          onDragStart={() => setDraggedProvider(index)}
          onDragOver={(event) => event.preventDefault()}
          onDrop={() => {
            if (draggedProvider !== null) moveProvider(draggedProvider, index);
            setDraggedProvider(null);
          }}
          onDragEnd={() => setDraggedProvider(null)}
        >
          <span>
            <span className="drag-handle">⋮⋮</span>
            {provider.display_name}
            <small className="muted"> · {provider.id} · {provider.models.length} model(s) · key {provider.key_present ? "saved" : "missing"}</small>
          </span>
          <span className="provider-row-actions">
            <button onClick={() => edit(provider)}>Edit</button>
            <button onClick={() => void remove(provider.id)}>Remove</button>
          </span>
        </div>
      ))}
      {!providers.length && <div className="muted small">No custom providers yet.</div>}
      {!draft && (
        <div className="action-row">
          <button className="primary" onClick={() => setDraft(emptyDraft())}>Add model provider</button>
          <button onClick={() => setDraft({
            ...emptyDraft(),
            id: "openrouter",
            display_name: "OpenRouter gateway",
            base_url: "https://openrouter.ai/api/v1",
            models: "openrouter/auto | OpenRouter Auto | 200000 | 8192",
          })}>Add OpenRouter gateway</button>
        </div>
      )}
      {draft && (
        <div className="provider-form">
          <label className="setting-field"><span>Provider ID</span><input value={draft.id} placeholder="nvidia" onChange={(event) => setDraft({ ...draft, id: event.target.value })} /></label>
          <label className="setting-field"><span>Display name</span><input value={draft.display_name} placeholder="NVIDIA NIM" onChange={(event) => setDraft({ ...draft, display_name: event.target.value })} /></label>
          <label className="setting-field"><span>Base URL</span><input value={draft.base_url} onChange={(event) => setDraft({ ...draft, base_url: event.target.value })} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void discover(); } }} /></label>
          <label className="setting-field"><span>API protocol</span><input value="OpenAI Chat Completions" readOnly /></label>
          <label className="setting-field"><span>API key</span><input type="password" value={draft.key} placeholder="leave blank to keep saved key" onChange={(event) => setDraft({ ...draft, key: event.target.value })} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void discover(); } }} /></label>
          <div className="setting-field">
            <span>Models · drag to order</span>
            <div className="model-order">
              {parseModels(draft.models).map((model, index) => (
                <div
                  key={`${model.id}-${index}`}
                  className="model-order-row"
                  draggable
                  onDragStart={() => setDraggedModel(index)}
                  onDragOver={(event) => event.preventDefault()}
                  onDrop={() => {
                    if (draggedModel !== null) moveModel(draggedModel, index);
                    setDraggedModel(null);
                  }}
                  onDragEnd={() => setDraggedModel(null)}
                >
                  <span className="drag-handle">⋮⋮</span>
                  <code>{model.id}</code>
                  <span className="muted">{model.name}</span>
                </div>
              ))}
            </div>
          </div>
          <label className="setting-field provider-models"><span>Models · one per line: id | name | context | max output</span><textarea rows={4} value={draft.models} placeholder="nvidia/nemotron-3.5-lightning-30b-a3b | Nemotron 3.5 Lightning | 262144 | 32768" onChange={(event) => setDraft({ ...draft, models: event.target.value })} /></label>
          <div className="action-row">
            <button onClick={() => void discover()} disabled={discovering}>{discovering ? "Fetching…" : "Fetch available models"}</button>
            <button onClick={() => void testDraft()} disabled={testing || !draft.models.trim()}>
              {testing ? "Testing…" : "Test provider"}
            </button>
          </div>
          {testResult && (
            <div className="setting-note">
              Test passed: {testResult.model} responded in {testResult.latency_ms} ms
              {testResult.message ? ` · ${testResult.message}` : ""}
            </div>
          )}
          {discovered.length > 0 && (
            <div className="discovered-models">
              <div className="setting-note">Select models to add or update · {discovered.length} found · {picked.size} selected · only already-added models start checked</div>
              <input
                className="discovered-search"
                placeholder="Search discovered models, e.g. nemo free"
                value={modelQuery}
                onChange={(event) => setModelQuery(event.target.value)}
              />
              {discovered
                .filter((model) => matchesQuery(model, modelQuery))
                .map((model) => (
                <label className="discovered-row" key={model.id}>
                  <input
                    type="checkbox"
                    checked={picked.has(model.id)}
                    onChange={(event) => {
                      const next = new Set(picked);
                      if (event.target.checked) next.add(model.id); else next.delete(model.id);
                      setPicked(next);
                    }}
                  />
                  <code>{model.id}</code>
                  <span className="muted">{model.name}</span>
                </label>
              ))}
              <div className="action-row">
                <button onClick={() => setPicked(new Set(discovered
                  .filter((model) => matchesQuery(model, modelQuery))
                  .map((model) => model.id)))}>Select visible</button>
                <button onClick={() => setPicked(new Set())}>Clear selection</button>
              </div>
              <div className="action-row">
                <button onClick={() => { setDiscovered([]); setPicked(new Set()); }}>Cancel</button>
                <button className="primary" onClick={applyDiscovered}>Apply selected</button>
              </div>
            </div>
          )}
          <div className="action-row">
            {providers.some((provider) => provider.id === draft.id) && (
              <button className="danger" onClick={() => { const id = draft.id; setDraft(null); void remove(id); }}>Delete provider</button>
            )}
            <button onClick={() => { setDraft(null); setDiscovered([]); setError(""); }}>Cancel</button>
            <button className="primary" onClick={() => void save()} disabled={saving}>{saving ? "Saving…" : "Save provider"}</button>
          </div>
        </div>
      )}
      {error && <div className="error">{error}</div>}
    </section>
  );
}
