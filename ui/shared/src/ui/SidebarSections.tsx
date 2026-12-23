import type { ProfilesResponse, Provider, Workspace } from "../types";

export function WorkspaceList({
  workspaces,
  active,
  onChoose,
  onRemove,
}: {
  workspaces: Workspace[];
  active: string;
  onChoose: (id: string) => void;
  onRemove: (workspace: Workspace) => void;
}) {
  return (
    <div className="workspace-list">
      {workspaces.map((item) => (
        <div key={item.id} className="workspace-row-wrap">
          <button
            type="button"
            className={`workspace-row ${item.id === active ? "active" : ""}`}
            onClick={() => onChoose(item.id)}
          >
            <span className="workspace-row-copy">
              <strong>{item.name}</strong>
              <small>{item.path}</small>
            </span>
          </button>
          {!item.builtin && (
            <button
              type="button"
              className="workspace-remove"
              title="Remove workspace"
              aria-label={`Remove ${item.name}`}
              onClick={() => onRemove(item)}
            >
              ×
            </button>
          )}
        </div>
      ))}
    </div>
  );
}

export function WorkspaceTabs({
  workspaces,
  open,
  active,
  onChoose,
  onClose,
  onAdd,
}: {
  workspaces: Workspace[];
  open: string[];
  active: string;
  onChoose: (id: string) => void;
  onClose: (id: string) => void;
  onAdd: () => void;
}) {
  return (
    <div className="workspace-tabs">
      {open.map((id) => {
        const item = workspaces.find((candidate) => candidate.id === id);
        return (
          <button key={id} className={`workspace-tab ${id === active ? "active" : ""}`} onClick={() => onChoose(id)}>
            {item?.name ?? id}
            {open.length > 1 && (
              <span className="tab-close" onClick={(event) => { event.stopPropagation(); onClose(id); }}>×</span>
            )}
          </button>
        );
      })}
      <button className="workspace-add" onClick={onAdd}>+ workspace</button>
    </div>
  );
}

export function ProviderList({
  providers,
  active,
  onSelect,
  detail,
}: {
  providers: Provider[];
  active?: string;
  onSelect: (id: string) => void;
  detail: (provider: Provider) => string;
}) {
  return (
    <>
      {providers.map((provider) => (
        <button
          key={provider.id}
          className={`provider ${provider.id === active ? "active" : ""}`}
          onClick={() => onSelect(provider.id)}
        >
          <span>{provider.label}</span>
          <small>{detail(provider)}</small>
        </button>
      ))}
    </>
  );
}

export function ProfileSelect({
  profiles,
  onChange,
}: {
  profiles: ProfilesResponse | null;
  onChange: (name: string) => void;
}) {
  return (
    <>
      <div className="sidebar-label">Profiles</div>
      <select
        className="profile-select"
        value={profiles?.active ?? ""}
        onChange={(event) => onChange(event.target.value)}
      >
        {profiles?.profiles.map((profile) => (
          <option key={profile.name} value={profile.name}>
            {profile.name} · {profile.model}
          </option>
        ))}
      </select>
    </>
  );
}
