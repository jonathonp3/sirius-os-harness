import { useCallback, useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { ProviderStatus } from "@sirius/harness-ui";
import { ProviderManager } from "./ProviderManager";

export function RemoteSettings({ onChanged }: { onChanged: () => void }) {
  const [status, setStatus] = useState<ProviderStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  const refresh = useCallback(async () => {
    try {
      setStatus(await client().providers());
      setError("");
    } catch (err) {
      setError(String(err));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const enabled = status?.remote_opt_in ?? (status ? !status.remote_hidden : false);

  async function toggle() {
    const next = !enabled;
    const prompt = next
      ? "Enable remote providers?\n\nChat content, tool calls, and prompts can be sent to the selected remote provider. Local-only mode remains the default until you choose a remote provider and restart."
      : "Return to local-only mode?\n\nRemote providers will be hidden, the selected provider will be reset to Local llama.cpp, and Lyra will require a restart to return to local-only operation.";
    if (!window.confirm(prompt)) return;
    setBusy(true);
    setError("");
    setMessage("");
    try {
      const result = await client().setRemoteProviders(next);
      setMessage(result.message ?? (next ? "Remote providers enabled." : "Remote providers disabled."));
      await refresh();
      onChanged();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <section>
        <h3>Remote providers</h3>
        <div className="setting-row">
          <span>Mode</span>
          <strong className={enabled ? "warn" : "ok"}>{enabled ? "Remote providers allowed" : "Local-only"}</strong>
        </div>
        <div className="setting-note">
          Local-only is the default. Enabling this exposes remote providers and remote provider management; chat content
          can then leave this machine. Remote provider selection still requires restarting Lyra.
        </div>
        {error && <div className="error">{error}</div>}
        {message && <div className="setting-note">{message}</div>}
        {enabled && status?.secrets_path && (
          <div className="setting-note">
            Built-in provider keys are read from <code>{status.secrets_path}</code>. Custom providers use the desktop
            keychain.
          </div>
        )}
        <div className="action-row">
          <button className={enabled ? "" : "primary"} onClick={() => void toggle()} disabled={busy}>
            {busy ? "Saving…" : enabled ? "Return to local-only" : "Enable remote providers"}
          </button>
        </div>
      </section>
      {enabled && (
        <ProviderManager
          onChanged={() => {
            void refresh();
            onChanged();
          }}
        />
      )}
    </>
  );
}
