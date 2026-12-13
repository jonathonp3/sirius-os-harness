import { useEffect, useState } from "react";
import { desktop } from "./desktop";
import type { TunableValues } from "./desktop";

type Draft = Record<keyof TunableValues, string>;

const EMPTY: Draft = {
  max_tokens: "",
  max_steps: "",
  temperature: "",
  max_children: "",
  max_depth: "",
};

const FIELDS: Array<{ key: keyof TunableValues; label: string; hint: string; step?: string; min?: string; max?: string }> = [
  { key: "max_tokens", label: "Max output tokens", hint: "Blank = automatic from the model/server window" },
  { key: "max_steps", label: "Max steps", hint: "Blank = engine default; maximum agent turns per request" },
  { key: "temperature", label: "Temperature", hint: "Blank = engine default; sampling temperature 0.0–2.0", step: "0.05", min: "0", max: "2" },
  { key: "max_children", label: "Max child agents", hint: "Blank = engine default for orchestrator sessions" },
  { key: "max_depth", label: "Max delegation depth", hint: "Blank = engine default for orchestrator sessions" },
];

export function TunablesSettings() {
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [status, setStatus] = useState("");
  const [available, setAvailable] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const bridge = desktop();
    if (!bridge?.getTunables) {
      setAvailable(false);
      return;
    }
    let cancelled = false;
    bridge.getTunables().then((value) => {
      if (cancelled) return;
      setDraft({
        max_tokens: value.max_tokens?.toString() ?? "",
        max_steps: value.max_steps?.toString() ?? "",
        temperature: value.temperature?.toString() ?? "",
        max_children: value.max_children?.toString() ?? "",
        max_depth: value.max_depth?.toString() ?? "",
      });
    }).catch((error) => { if (!cancelled) setStatus(String(error)); });
    return () => { cancelled = true; };
  }, []);

  const change = (key: keyof TunableValues, value: string) => {
    setDraft((current) => ({ ...current, [key]: value }));
  };

  const payload = (source: Draft): TunableValues => {
    const value: TunableValues = {};
    for (const field of FIELDS) {
      const text = source[field.key].trim();
      if (!text) continue;
      const number = Number(text);
      if (!Number.isFinite(number)) throw new Error(`${field.label} must be a number`);
      value[field.key] = number;
    }
    return value;
  };

  const save = async (source: Draft) => {
    const bridge = desktop();
    if (!bridge?.saveTunables) return;
    try {
      const value = payload(source);
      setBusy(true);
      setStatus("Saving and restarting the local backend…");
      await bridge.saveTunables(value);
      setStatus("Saved.");
    } catch (error) {
      setStatus(String(error));
      setBusy(false);
    }
  };

  const reset = async () => {
    setDraft(EMPTY);
    await save(EMPTY);
  };

  return (
    <section>
      <h3>Tunables</h3>
      <div className="setting-note">
        Blank fields use the built-in default for this app. Saving restarts the local backend so the next message uses the new values.
      </div>
      {!available && <div className="setting-note">Tunables are available in the desktop app.</div>}
      {available && FIELDS.map((field) => (
        <label className="setting-field" key={field.key}>
          <span>{field.label}</span>
          <input
            type="number"
            step={field.step}
            min={field.min}
            max={field.max}
            value={draft[field.key]}
            placeholder="default"
            onChange={(event) => change(field.key, event.target.value)}
            disabled={busy}
          />
          <small className="setting-note">{field.hint}</small>
        </label>
      ))}
      {available && (
        <div className="action-row">
          <button onClick={() => void reset()} disabled={busy}>Use defaults</button>
          <button className="primary" onClick={() => void save(draft)} disabled={busy}>Save tunables</button>
        </div>
      )}
      {status && <div className="setting-note">{status}</div>}
    </section>
  );
}
