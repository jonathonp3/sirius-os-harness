import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { PromptTemplate, WorkflowPreset, WorkflowSettings } from "@sirius/harness-ui";

function settingsSummary(settings: WorkflowSettings): string {
  return [
    settings.effort,
    settings.permission,
    settings.teamwork ? "teamwork" : "",
    settings.orchestrator ? "orchestrator" : "",
    settings.plan ? "plan" : "",
    settings.web ? "web" : "",
    settings.documents ? "docs" : "",
  ]
    .filter(Boolean)
    .join(" · ");
}

export function LibraryPanel({
  open,
  prompt,
  settings,
  onPromptChange,
  onApplySettings,
  onClose,
}: {
  open: boolean;
  prompt: string;
  settings: WorkflowSettings;
  onPromptChange: (prompt: string) => void;
  onApplySettings: (settings: WorkflowSettings) => void;
  onClose: () => void;
}) {
  const [templates, setTemplates] = useState<PromptTemplate[]>([]);
  const [presets, setPresets] = useState<WorkflowPreset[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  const refresh = useCallback(async () => {
    try {
      const [nextTemplates, nextPresets] = await Promise.all([
        client().promptTemplates(),
        client().workflowPresets(),
      ]);
      setTemplates(nextTemplates);
      setPresets(nextPresets);
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    if (open) void refresh();
  }, [open, refresh]);

  function insertTemplate(template: PromptTemplate) {
    if (prompt.trim() && !window.confirm("Replace the current prompt with this template?")) return;
    onPromptChange(template.content);
    onClose();
  }

  async function saveCurrentPrompt() {
    if (!prompt.trim()) {
      setError("Write a prompt before saving a template.");
      return;
    }
    const title = window.prompt("Prompt template name");
    if (!title?.trim()) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      await client().savePromptTemplate({
        title: title.trim(),
        description: "Saved from the composer.",
        content: prompt,
      });
      setMessage(`Saved template: ${title.trim()}`);
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function deleteTemplate(template: PromptTemplate) {
    if (!window.confirm(`Delete prompt template "${template.title}"?`)) return;
    setBusy(true);
    try {
      await client().deletePromptTemplate(template.id);
      setMessage(`Deleted template: ${template.title}`);
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function saveCurrentWorkflow() {
    const name = window.prompt("Workflow preset name");
    if (!name?.trim()) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      await client().saveWorkflowPreset({
        name: name.trim(),
        description: "Saved from the current chat settings and prompt.",
        prompt,
        settings,
      });
      setMessage(`Saved workflow preset: ${name.trim()}`);
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  function applyPreset(preset: WorkflowPreset) {
    if (preset.prompt.trim() && prompt.trim() && !window.confirm("Replace the current prompt and apply this workflow preset?")) {
      return;
    }
    onApplySettings(preset.settings);
    if (preset.prompt.trim()) onPromptChange(preset.prompt);
    onClose();
  }

  async function deletePreset(preset: WorkflowPreset) {
    if (!window.confirm(`Delete workflow preset "${preset.name}"?`)) return;
    setBusy(true);
    try {
      await client().deleteWorkflowPreset(preset.id);
      setMessage(`Deleted workflow preset: ${preset.name}`);
      await refresh();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Prompt &amp; workflow library</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <p className="muted small">
          Prompt templates can be inserted into the composer. Workflow presets save the prompt plus agent effort,
          permissions, plan/orchestrator/teamwork state, and web/document toggles. Full Access is never stored or
          granted by a preset.
        </p>
        {error && <div className="error">{error}</div>}
        {message && <div className="setting-note">{message}</div>}

        <section>
          <div className="tool-entry-head">
            <strong>Prompt templates</strong>
            <button className="ghost" onClick={() => void saveCurrentPrompt()} disabled={busy || !prompt.trim()}>
              Save current prompt
            </button>
          </div>
          {templates.map((template) => (
            <section className="tool-entry" key={template.id}>
              <div className="tool-entry-head">
                <strong>{template.title}</strong>
                <span className="muted small">{template.builtin ? "built-in" : "custom"}</span>
              </div>
              {template.description && <div className="muted small">{template.description}</div>}
              <div className="action-row">
                <button className="primary" onClick={() => insertTemplate(template)}>Insert</button>
                {!template.builtin && (
                  <button className="ghost" onClick={() => void deleteTemplate(template)} disabled={busy}>Delete</button>
                )}
              </div>
            </section>
          ))}
        </section>

        <section>
          <div className="tool-entry-head">
            <strong>Workflow presets</strong>
            <button className="ghost" onClick={() => void saveCurrentWorkflow()} disabled={busy}>
              Save current workflow
            </button>
          </div>
          {presets.map((preset) => (
            <section className="tool-entry" key={preset.id}>
              <div className="tool-entry-head">
                <strong>{preset.name}</strong>
                <span className="muted small">{settingsSummary(preset.settings)}</span>
              </div>
              {preset.description && <div className="muted small">{preset.description}</div>}
              <div className="action-row">
                <button className="primary" onClick={() => applyPreset(preset)}>Apply</button>
                <button className="ghost" onClick={() => void deletePreset(preset)} disabled={busy}>Delete</button>
              </div>
            </section>
          ))}
          {!presets.length && <div className="muted small">No workflow presets saved yet.</div>}
        </section>
      </aside>
    </div>
  );
}
