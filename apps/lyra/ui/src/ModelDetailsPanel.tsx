import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { LocalModelDetails } from "@sirius/harness-ui";

const humanSize = (bytes: number) => {
  if (!bytes) return "missing or unknown size";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
};

function CompanionSection({
  title,
  companion,
}: {
  title: string;
  companion: LocalModelDetails["mmproj"];
}) {
  if (!companion) {
    return (
      <section>
        <h3>{title}</h3>
        <div className="muted small">Not configured or found.</div>
      </section>
    );
  }
  return (
    <section>
      <h3>{title}</h3>
      <div className="setting-row">
        <span>Status</span>
        <strong className={companion.present ? "ok" : "warn"}>
          {companion.present ? "present" : "missing"}
        </strong>
      </div>
      <div className="setting-note">
        {companion.name} · {humanSize(companion.size)} · source: {companion.source}
      </div>
      <div className="model-detail-path"><code>{companion.path}</code></div>
    </section>
  );
}

export function ModelDetailsPanel({
  open,
  path,
  onClose,
}: {
  open: boolean;
  path?: string;
  onClose: () => void;
}) {
  const [details, setDetails] = useState<LocalModelDetails | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    if (!open || !path) return;
    let cancelled = false;
    setDetails(null);
    setError("");
    setLoading(true);
    client().localModelDetails(path)
      .then((next) => {
        if (!cancelled) setDetails(next);
      })
      .catch((err) => {
        if (!cancelled) setError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, path]);

  if (!open) return null;
  const tuning = details?.tuning ?? {};
  const tuningEntries = Object.entries(tuning);
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>{details ? `${details.alias} details` : "Model details"}</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        {error && <div className="error">{error}</div>}
        {loading && <div className="muted small">Loading model details…</div>}
        {details && (
          <>
            <div className="model-detail-path"><code>{details.path}</code></div>
            {details.missing_shards.length > 0 && (
              <div className="error">
                Incomplete split model; missing: {details.missing_shards.join(", ")}
              </div>
            )}
            <section>
              <h3>Model</h3>
              <div className="setting-note">
                {humanSize(details.size)} · {details.quant ?? "unknown quant"} ·{" "}
                {details.architecture ?? "unknown architecture"} · {details.split_count} shard(s)
              </div>
              <div className="setting-row"><span>Selected</span><strong>{details.selected ? "yes" : "no"}</strong></div>
              <div className="setting-row">
                <span>Runtime</span>
                <strong className={details.healthy ? "ok" : "warn"}>
                  {details.active ? "active and healthy" : details.healthy ? "healthy, not active" : "not healthy"}
                </strong>
              </div>
            </section>

            <section>
              <h3>Shards ({details.shards.length})</h3>
              {details.shards.map((shard) => (
                <div className="tool-entry" key={shard.path}>
                  <div className="tool-entry-head">
                    <strong>{shard.index} of {shard.count}</strong>
                    <span className={shard.present ? "ok" : "warn"}>
                      {shard.present ? "present" : "missing"}
                    </span>
                  </div>
                  <div className="muted small">{shard.name} · {humanSize(shard.size)}</div>
                  <div className="model-detail-path"><code>{shard.path}</code></div>
                </div>
              ))}
            </section>

            <CompanionSection title="Vision projector" companion={details.mmproj} />
            <CompanionSection title="Extra shard (PLE)" companion={details.ple} />

            {tuningEntries.length > 0 && (
              <section>
                <h3>Selected tuning</h3>
                {tuningEntries.map(([key, value]) => (
                  <div className="setting-row" key={key}>
                    <span>{key}</span>
                    <code>{String(value)}</code>
                  </div>
                ))}
              </section>
            )}
          </>
        )}
      </aside>
    </div>
  );
}
