import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { ManagedModel, ManagedProvider } from "@sirius/harness-ui";

type Draft = {
  id: string;
  display_name: string;
  base_url: string;
  api: string;
  key: string;
  models: string;
};

const emptyDraft = (): Draft => ({
  id: "",
  display_name: "",
  base_url: "https://",
  api: "openai-completions",
  key: "",
  models: "",
});

function parseModels(value: string): ManagedModel[] {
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

export function ProviderManager({ onChanged }: { onChanged?: () => void }) {
  const [providers, setProviders] = useState<ManagedProvider[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [discovering, setDiscovering] = useState(false);

  async function load() {
    try {
      setProviders(await client().managedProviders());
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }

  useEffect(() => { void load(); }, []);

  function edit(provider: ManagedProvider) {
    setDraft({
      id: provider.id,
      display_name: provider.display_name,
      base_url: provider.base_url,
      api: provider.api,
      key: "",
      models: provider.models
        .map((model) => [model.id, model.name, model.context_window ?? "", model.max_tokens ?? ""].join(" | "))
        .join("\n"),
    });
    setError("");
  }

  async function save() {
    if (!draft) return;
    const models = parseModels(draft.models);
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
      setError("");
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
    try {
      const found = await client().discoverManagedModels(draft.base_url, draft.key.trim() || undefined, draft.id.trim() || undefined);
      const current = new Map(parseModels(draft.models).map((model) => [model.id, model]));
      for (const model of found) current.set(model.id, {
        id: model.id,
        name: model.name || model.id,
        context_window: model.context_window,
        max_tokens: model.max_tokens,
      });
      setDraft({
        ...draft,
        models: [...current.values()]
          .map((model) => [model.id, model.name, model.context_window ?? "", model.max_tokens ?? ""].join(" | "))
          .join("\n"),
      });
      setError("");
    } catch (err) {
      setError(String(err));
    } finally {
      setDiscovering(false);
    }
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
        Add any OpenAI-compatible endpoint. API keys are stored in the desktop keychain, not in models.json.
      </div>
      {providers.map((provider) => (
        <div className="setting-row provider-row" key={provider.id}>
          <span>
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
          <label className="setting-field"><span>Base URL</span><input value={draft.base_url} onChange={(event) => setDraft({ ...draft, base_url: event.target.value })} /></label>
          <label className="setting-field"><span>API protocol</span><input value="OpenAI Chat Completions" readOnly /></label>
          <label className="setting-field"><span>API key</span><input type="password" value={draft.key} placeholder="leave blank to keep saved key" onChange={(event) => setDraft({ ...draft, key: event.target.value })} /></label>
          <label className="setting-field provider-models"><span>Models · one per line: id | name | context | max output</span><textarea rows={5} value={draft.models} placeholder="nvidia/nemotron-3.5-lightning-30b-a3b | Nemotron 3.5 Lightning | 262144 | 32768" onChange={(event) => setDraft({ ...draft, models: event.target.value })} /></label>
          <div className="action-row">
            <button onClick={() => void discover()} disabled={discovering}>{discovering ? "Fetching…" : "Fetch available models"}</button>
          </div>
          <div className="action-row">
            <button onClick={() => { setDraft(null); setError(""); }}>Cancel</button>
            <button className="primary" onClick={() => void save()} disabled={saving}>{saving ? "Saving…" : "Save provider"}</button>
          </div>
        </div>
      )}
      {error && <div className="error">{error}</div>}
    </section>
  );
}
