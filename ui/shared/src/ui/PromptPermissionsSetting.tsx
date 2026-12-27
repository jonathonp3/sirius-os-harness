import { useEffect, useState } from "react";
import { client } from "../api";

/**
 * Shared switch for disabling tool approval prompts. The setting lives in the
 * harness config and is read by Vega, Altair, Deneb, Lyra, and the server.
 */
export function PromptPermissionsSetting() {
  const [disabled, setDisabled] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    void client().promptPermissions().then((result) => {
      if (!cancelled) setDisabled(!result.enabled);
    }).catch((reason) => {
      if (!cancelled) setError(String(reason));
    });
    return () => {
      cancelled = true;
    };
  }, []);

  async function update(next: boolean) {
    setDisabled(next);
    setSaving(true);
    setError("");
    try {
      const result = await client().setPromptPermissions(!next);
      setDisabled(!result.enabled);
    } catch (reason) {
      setDisabled(!next);
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      <label className="setting-field">
        <span>Disable permission prompts</span>
        <input
          type="checkbox"
          checked={disabled}
          disabled={saving}
          onChange={(event) => void update(event.target.checked)}
        />
      </label>
      <div className="setting-note">
        On by default and shared by all four apps. Tools, shell commands, and web
        downloads run immediately without asking. Stop ends the run, but completed
        actions cannot be undone. The current permission mode's tool and sandbox
        limits still apply.
      </div>
      {error && <div className="setting-note">{error}</div>}
    </>
  );
}
