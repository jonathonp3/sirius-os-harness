//! Shared-folder session sync and multi-user sharing.
//!
//! The sync folder can be any mounted cloud-drive or network folder. Each
//! owner writes into their own namespace; other owners' sessions are exposed
//! as shared sessions and can be copied into the local chat list.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::session::{self, Session, SessionIndex, SessionMeta, SessionSummary};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncConfig {
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub last_sync_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedSession {
    pub owner: String,
    pub owner_id: String,
    pub id: String,
    pub title: String,
    pub model: String,
    pub workspace_name: String,
    pub message_count: usize,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub owner: String,
    pub folder: String,
    pub pushed: usize,
    pub pulled: usize,
    pub unchanged: usize,
    pub shared: Vec<SharedSession>,
    pub synced_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct RemoteMeta {
    owner: String,
    owner_id: String,
    id: String,
    title: String,
    model: String,
    workspace: String,
    workspace_name: String,
    message_count: usize,
    updated_at: u64,
    pinned: bool,
}

impl RemoteMeta {
    fn from_summary(owner: &str, owner_id: &str, summary: &SessionSummary) -> Self {
        Self {
            owner: owner.to_string(),
            owner_id: owner_id.to_string(),
            id: summary.id.clone(),
            title: summary.title.clone(),
            model: summary.model.clone(),
            workspace: summary.workspace.clone(),
            workspace_name: summary.workspace_name.clone(),
            message_count: summary.message_count,
            updated_at: summary.updated_at,
            pinned: summary.pinned,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OwnerInfo {
    name: String,
    id: String,
    updated_at: u64,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn sync_config_path() -> PathBuf {
    crate::config_root().join("sync.json")
}

fn expand_home(value: &str) -> PathBuf {
    if value == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    }
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(value)
}

pub fn load_sync_config() -> Result<SyncConfig> {
    match std::fs::read_to_string(sync_config_path()) {
        Ok(text) => serde_json::from_str(&text).context("parsing sync.json"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(SyncConfig::default()),
        Err(error) => Err(error).context("reading sync.json"),
    }
}

pub fn save_sync_config(folder: &str, owner: &str) -> Result<SyncConfig> {
    let folder = folder.trim();
    let owner = owner.trim();
    if !folder.is_empty() {
        let path = expand_home(folder);
        if !path.is_absolute() {
            bail!("sync folder must be an absolute path");
        }
        std::fs::create_dir_all(&path)
            .with_context(|| format!("creating sync folder {}", path.display()))?;
    }
    if !folder.is_empty() && owner.is_empty() {
        bail!("owner name is required when sync is enabled");
    }
    let mut config = load_sync_config()?;
    config.folder = folder.to_string();
    config.owner = owner.to_string();
    let path = sync_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(&config)? + "\n")?;
    std::fs::rename(&temp, &path)?;
    Ok(config)
}

fn fnv1a(value: &[u8]) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in value {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "user".to_string() } else { out }
}

fn owner_id(owner: &str) -> String {
    let normalized = owner.trim().to_lowercase();
    format!("{}-{:08x}", slug(&normalized), fnv1a(normalized.as_bytes()))
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && !id.contains('/') && !id.contains('\\') && !id.contains("..")
}

fn valid_owner_id(id: &str) -> bool {
    !id.is_empty()
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains("..")
        && id.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_')
}

async fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(Some(serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

async fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let temp = path.with_extension("sync-tmp");
    tokio::fs::write(&temp, bytes)
        .await
        .with_context(|| format!("writing {}", temp.display()))?;
    tokio::fs::rename(&temp, path)
        .await
        .with_context(|| format!("renaming {}", path.display()))?;
    Ok(())
}

fn set_modified(path: &Path, millis: u64) -> Result<()> {
    let time = UNIX_EPOCH + Duration::from_millis(millis);
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.set_modified(time)?;
    Ok(())
}

fn owner_dir(folder: &Path, owner_id: &str) -> PathBuf {
    folder.join("users").join(owner_id)
}

fn remote_log_path(folder: &Path, owner_id: &str, session_id: &str) -> PathBuf {
    owner_dir(folder, owner_id)
        .join("sessions")
        .join(format!("{session_id}.jsonl"))
}

fn remote_meta_path(folder: &Path, owner_id: &str, session_id: &str) -> PathBuf {
    owner_dir(folder, owner_id)
        .join("sessions")
        .join(format!("{session_id}.meta.json"))
}

async fn write_owner_info(folder: &Path, owner: &str, owner_id: &str) -> Result<()> {
    let info = OwnerInfo {
        name: owner.to_string(),
        id: owner_id.to_string(),
        updated_at: now_millis(),
    };
    write_atomic(
        &owner_dir(folder, owner_id).join("owner.json"),
        serde_json::to_string_pretty(&info)?.as_bytes(),
    )
    .await
}

async fn push_session(
    data_dir: &Path,
    folder: &Path,
    owner: &str,
    owner_id: &str,
    summary: &SessionSummary,
) -> Result<()> {
    let local = data_dir
        .join("sessions")
        .join(format!("{}.jsonl", summary.id));
    let bytes = tokio::fs::read(&local)
        .await
        .with_context(|| format!("reading {}", local.display()))?;
    let remote = remote_log_path(folder, owner_id, &summary.id);
    write_atomic(&remote, &bytes).await?;
    let meta = RemoteMeta::from_summary(owner, owner_id, summary);
    write_atomic(
        &remote_meta_path(folder, owner_id, &summary.id),
        serde_json::to_string_pretty(&meta)?.as_bytes(),
    )
    .await?;
    Ok(())
}

async fn pull_session(
    data_dir: &Path,
    folder: &Path,
    owner_id: &str,
    meta: &RemoteMeta,
) -> Result<bool> {
    let remote = remote_log_path(folder, owner_id, &meta.id);
    let bytes = match tokio::fs::read(&remote).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).with_context(|| format!("reading {}", remote.display())),
    };
    let local = data_dir
        .join("sessions")
        .join(format!("{}.jsonl", meta.id));
    if let Some(parent) = local.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    write_atomic(&local, &bytes).await?;
    set_modified(&local, meta.updated_at)?;
    Ok(true)
}

fn shared_from_meta(meta: RemoteMeta) -> SharedSession {
    SharedSession {
        owner: meta.owner,
        owner_id: meta.owner_id,
        id: meta.id,
        title: meta.title,
        model: meta.model,
        workspace_name: meta.workspace_name,
        message_count: meta.message_count,
        updated_at: meta.updated_at,
    }
}

async fn shared_sessions_in(folder: &Path, exclude_owner_id: Option<&str>) -> Result<Vec<SharedSession>> {
    let users_dir = folder.join("users");
    let mut entries = match tokio::fs::read_dir(&users_dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", users_dir.display())),
    };
    let mut shared = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_dir() {
            continue;
        }
        let Some(owner_id) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !valid_owner_id(&owner_id) || exclude_owner_id.is_some_and(|exclude| exclude == owner_id) {
            continue;
        }
        let sessions_dir = entry.path().join("sessions");
        let mut sessions = match tokio::fs::read_dir(&sessions_dir).await {
            Ok(sessions) => sessions,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).with_context(|| format!("reading {}", sessions_dir.display())),
        };
        while let Some(session) = sessions.next_entry().await? {
            let path = session.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.ends_with(".meta.json") {
                continue;
            }
            let Ok(Some(meta)) = read_json::<RemoteMeta>(&path).await else {
                continue;
            };
            if meta.owner_id != owner_id {
                continue;
            }
            shared.push(shared_from_meta(meta));
        }
    }
    shared.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    Ok(shared)
}

pub async fn list_shared_sessions() -> Result<Vec<SharedSession>> {
    let config = load_sync_config()?;
    if config.folder.trim().is_empty() {
        return Ok(Vec::new());
    }
    let folder = expand_home(&config.folder);
    let exclude = if config.owner.trim().is_empty() {
        None
    } else {
        Some(owner_id(&config.owner))
    };
    shared_sessions_in(&folder, exclude.as_deref()).await
}

async fn sync_with(data_dir: &Path, folder: &Path, owner: &str) -> Result<SyncReport> {
    if owner.trim().is_empty() {
        bail!("owner name is required when sync is enabled");
    }
    let owner_id = owner_id(owner);
    let owner_sessions = owner_dir(folder, &owner_id).join("sessions");
    tokio::fs::create_dir_all(&owner_sessions)
        .await
        .with_context(|| format!("creating {}", owner_sessions.display()))?;
    write_owner_info(folder, owner, &owner_id).await?;

    let (sessions, mut index) = session::list_sessions(data_dir).await?;
    let mut local: HashMap<String, SessionSummary> = sessions
        .into_iter()
        .map(|summary| (summary.id.clone(), summary))
        .collect();
    let mut pushed = 0usize;
    let mut pulled = 0usize;
    let mut unchanged = 0usize;
    let mut index_changed = false;
    let mut touched = HashSet::new();

    for summary in local.values() {
        touched.insert(summary.id.clone());
        let remote_meta: Option<RemoteMeta> = read_json(&remote_meta_path(folder, &owner_id, &summary.id)).await?;
        if let Some(remote_meta) = remote_meta {
            if remote_meta.updated_at > summary.updated_at {
                if pull_session(data_dir, folder, &owner_id, &remote_meta).await? {
                    pulled += 1;
                    if remote_meta.title != summary.title || remote_meta.pinned != summary.pinned {
                        index.sessions.insert(
                            summary.id.clone(),
                            SessionMeta {
                                title: Some(remote_meta.title.clone()),
                                pinned: remote_meta.pinned,
                            },
                        );
                        index_changed = true;
                    }
                }
            } else if remote_meta.updated_at < summary.updated_at {
                push_session(data_dir, folder, owner, &owner_id, summary).await?;
                pushed += 1;
            } else {
                unchanged += 1;
                let next = RemoteMeta::from_summary(owner, &owner_id, summary);
                if next != remote_meta {
                    write_atomic(
                        &remote_meta_path(folder, &owner_id, &summary.id),
                        serde_json::to_string_pretty(&next)?.as_bytes(),
                    )
                    .await?;
                }
            }
        } else {
            push_session(data_dir, folder, owner, &owner_id, summary).await?;
            pushed += 1;
        }
    }

    let mut remote_entries = tokio::fs::read_dir(&owner_sessions).await?;
    while let Some(entry) = remote_entries.next_entry().await? {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".meta.json") {
            continue;
        }
        let Ok(Some(remote_meta)) = read_json::<RemoteMeta>(&path).await else {
            continue;
        };
        if !valid_session_id(&remote_meta.id) || touched.contains(&remote_meta.id) {
            continue;
        }
        if pull_session(data_dir, folder, &owner_id, &remote_meta).await? {
            pulled += 1;
            index.sessions.insert(
                remote_meta.id.clone(),
                SessionMeta {
                    title: Some(remote_meta.title.clone()),
                    pinned: remote_meta.pinned,
                },
            );
            index_changed = true;
            let id = remote_meta.id.clone();
            let title = remote_meta.title.clone();
            let model = remote_meta.model.clone();
            let updated_at = remote_meta.updated_at;
            let pinned = remote_meta.pinned;
            let message_count = remote_meta.message_count;
            let workspace = remote_meta.workspace.clone();
            let workspace_name = remote_meta.workspace_name.clone();
            local.insert(id.clone(), SessionSummary {
                id,
                title,
                model,
                created_at: 0,
                updated_at,
                pinned,
                message_count,
                workspace,
                workspace_name,
            });
        }
    }

    if index_changed {
        index.save(data_dir).await?;
    }
    let shared = shared_sessions_in(folder, Some(&owner_id)).await?;
    let synced_at = now_millis();
    Ok(SyncReport {
        owner: owner.to_string(),
        folder: folder.display().to_string(),
        pushed,
        pulled,
        unchanged,
        shared,
        synced_at,
    })
}

pub async fn sync_now(data_dir: &Path) -> Result<SyncReport> {
    let mut config = load_sync_config()?;
    if config.folder.trim().is_empty() {
        bail!("sync folder is not configured");
    }
    if config.owner.trim().is_empty() {
        bail!("owner name is required when sync is enabled");
    }
    let folder = expand_home(&config.folder);
    let report = sync_with(data_dir, &folder, config.owner.trim()).await?;
    config.last_sync_at = report.synced_at;
    let path = sync_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(&config)? + "\n")?;
    std::fs::rename(&temp, &path)?;
    Ok(report)
}

async fn import_shared_session_in(
    data_dir: &Path,
    folder: &Path,
    owner_id: &str,
    session_id: &str,
) -> Result<SessionSummary> {
    if !valid_owner_id(owner_id) || !valid_session_id(session_id) {
        bail!("invalid shared session reference");
    }
    let meta: RemoteMeta = read_json(&remote_meta_path(folder, owner_id, session_id))
        .await?
        .with_context(|| format!("shared session metadata not found: {session_id}"))?;
    if meta.id != session_id || meta.owner_id != owner_id {
        bail!("shared session metadata does not match its folder");
    }
    let bytes = tokio::fs::read(remote_log_path(folder, owner_id, session_id))
        .await
        .with_context(|| format!("reading shared session {session_id}"))?;
    let copy = Session::create(data_dir, &meta.model).await?;
    write_atomic(copy.path(), &bytes).await?;
    set_modified(copy.path(), meta.updated_at)?;
    let mut index = SessionIndex::load(data_dir).await?;
    index.sessions.insert(
        copy.id.clone(),
        SessionMeta {
            title: Some(format!("{} — shared by {}", meta.title, meta.owner)),
            pinned: false,
        },
    );
    index.save(data_dir).await?;
    let index = SessionIndex::load(data_dir).await?;
    let session = Session::open(data_dir, &copy.id).await?;
    session.summary(data_dir, &index).await
}

pub async fn import_shared_session(
    data_dir: &Path,
    owner_id: &str,
    session_id: &str,
) -> Result<SessionSummary> {
    let config = load_sync_config()?;
    if config.folder.trim().is_empty() {
        bail!("sync folder is not configured");
    }
    let folder = expand_home(&config.folder);
    import_shared_session_in(data_dir, &folder, owner_id, session_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Message;

    async fn session_with_message(data_dir: &Path, text: &str) -> SessionSummary {
        let session = Session::create(data_dir, "test-model").await.unwrap();
        session
            .append(serde_json::json!({ "type": "message", "message": Message::user(text) }))
            .await
            .unwrap();
        session
            .append(serde_json::json!({
                "type": "message",
                "message": Message::assistant(format!("reply to {text}"), Vec::new())
            }))
            .await
            .unwrap();
        let index = SessionIndex::load(data_dir).await.unwrap();
        session.summary(data_dir, &index).await.unwrap()
    }

    #[tokio::test]
    async fn sync_pushes_and_pulls_same_owner_sessions() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let summary = session_with_message(source.path(), "sync me").await;
        let first = sync_with(source.path(), shared.path(), "Alice").await.unwrap();
        assert_eq!(first.pushed, 1);
        let second = sync_with(target.path(), shared.path(), "Alice").await.unwrap();
        assert_eq!(second.pulled, 1);
        let (sessions, _) = session::list_sessions(target.path()).await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, summary.id);
        assert!(sessions[0].title.contains("sync me"));
    }

    #[tokio::test]
    async fn other_owners_see_and_import_shared_sessions() {
        let alice = tempfile::tempdir().unwrap();
        let bob = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        session_with_message(alice.path(), "shared prompt").await;
        sync_with(alice.path(), shared.path(), "Alice").await.unwrap();
        let report = sync_with(bob.path(), shared.path(), "Bob").await.unwrap();
        assert_eq!(report.shared.len(), 1);
        let remote = &report.shared[0];
        assert_eq!(remote.owner, "Alice");
        let imported = import_shared_session_in(bob.path(), shared.path(), &remote.owner_id, &remote.id)
            .await
            .unwrap();
        assert!(imported.title.contains("shared by Alice"));
        let (sessions, _) = session::list_sessions(bob.path()).await.unwrap();
        assert_eq!(sessions.len(), 1);
    }
}
