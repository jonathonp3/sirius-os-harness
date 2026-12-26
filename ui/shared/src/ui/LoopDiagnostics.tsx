import { useEffect, useState } from "react";
import { loopAdvice, loopKindLabel, type LoopDiagnostic } from "./chat";
import { desktop } from "./desktop";

export type LoopDiagnosticSettings = {
  model: string;
  effort: string;
  toolProfile: string;
  permission: string;
  mode: string;
  teamwork: boolean;
  toolCallsShown?: boolean;
  maxSteps: string;
  maxTokens: string;
};

export function LoopDiagnostics({
  open,
  appName,
  diagnostic,
  settings,
  onClose,
  onOpenSettings,
}: {
  open: boolean;
  appName: string;
  diagnostic: LoopDiagnostic | null;
  settings: LoopDiagnosticSettings;
  onClose: () => void;
  onOpenSettings: () => void;
}) {
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!open) return;
    setCopied(false);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const kindLabel = diagnostic ? loopKindLabel(diagnostic.kind) : "No loop guard event yet";
  const detail = diagnostic?.detail
    ?? "The guard has not fired in this chat. It reacts to repeated identical tool calls, repeated reads of the same path, repeated stored-result retrieval, and repeated model output.";
  const advice = loopAdvice(diagnostic?.kind ?? "unknown");
  const heading = diagnostic ? "Loop detected" : "No loop detected";
  const toolCalls = settings.toolCallsShown === undefined
    ? null
    : settings.toolCallsShown ? "shown" : "hidden";
  const copyText = `${appName} loop diagnostics\nKind: ${kindLabel}\nDetail: ${detail}\nModel: ${settings.model}\nEffort: ${settings.effort}\nTool profile: ${settings.toolProfile}\nPermission: ${settings.permission}\nMode: ${settings.mode}\nTeamwork: ${settings.teamwork}${toolCalls === null ? "" : `\nTool calls shown: ${toolCalls}`}\nMax steps: ${settings.maxSteps}\nMax output tokens: ${settings.maxTokens}\nAdvice: ${advice}\n`;

  async function copy() {
    const bridge = desktop();
    if (bridge?.copyText) {
      await bridge.copyText(copyText);
    } else if (navigator.clipboard) {
      await navigator.clipboard.writeText(copyText);
    }
    setCopied(true);
  }

  const rows: Array<[string, string]> = [
    ["Model", settings.model],
    ["Effort", settings.effort],
    ["Tool profile", settings.toolProfile],
    ["Permission", settings.permission],
    ["Mode", settings.mode],
    ["Teamwork", settings.teamwork ? "enabled" : "off"],
    ...(toolCalls === null ? [] : [["Tool calls shown", toolCalls] as [string, string]]),
    ["Max steps", settings.maxSteps],
    ["Max output tokens", settings.maxTokens],
  ];

  return (
    <div className="loop-dialog-scrim" onClick={onClose}>
      <section
        className="loop-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="loop-diagnostics-title"
        onClick={(event) => event.stopPropagation()}
      >
        <header>
          <strong id="loop-diagnostics-title">Loop diagnostics</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        <h3>{heading}</h3>
        <div className="loop-dialog-kind">{kindLabel}</div>
        <p className="loop-dialog-detail">{detail}</p>
        <h4>Current settings</h4>
        <dl className="loop-dialog-settings">
          {rows.map(([label, value]) => (
            <div className="loop-dialog-setting" key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
        <h4>What to try</h4>
        <p className="loop-dialog-advice">{advice}</p>
        <p className="muted small">
          Changing settings affects the next message, not the interrupted run. Start a new chat if
          the old loop context keeps the model stuck.
        </p>
        <div className="loop-dialog-actions">
          <button onClick={() => void copy()}>{copied ? "Copied" : "Copy diagnostics"}</button>
          <button className="primary" onClick={onOpenSettings}>Open settings</button>
        </div>
      </section>
    </div>
  );
}
