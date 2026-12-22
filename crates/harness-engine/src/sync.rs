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
use sha2::{Digest, Sha256};

use crate::session::{self, Session, SessionIndex, SessionMeta, SessionSummary};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncConfig {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub token: String,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostedAccount {
    pub id: String,
    pub name: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredAccount {
    id: String,
    name: String,
    token_hash: String,
    created_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HostedAccountsFile {
    #[serde(default)]
    accounts: Vec<StoredAccount>,
}

#[derive(Debug, Deserialize)]
struct HostedListResponse {
    owner: String,
    own: Vec<RemoteMeta>,
    shared: Vec<SharedSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteMeta {
    pub owner: String,
    pub owner_id: String,
    pub id: String,
    pub title: String,
    pub model: String,
    pub workspace: String,
    pub workspace_name: String,
    pub message_count: usize,
    pub updated_at: u64,
    pub pinned: bool,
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
        Ok(text) => {
            let mut config: SyncConfig = serde_json::from_str(&text).context("parsing sync.json")?;
            if config.mode.trim().is_empty() {
                config.mode = if config.server_url.trim().is_empty() {
                    "folder".to_string()
                } else {
                    "hosted".to_string()
                };
            }
            Ok(config)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(SyncConfig::default()),
        Err(error) => Err(error).context("reading sync.json"),
    }
}

fn write_sync_config(config: &SyncConfig) -> Result<()> {
    let path = sync_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(config)? + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&temp, &path)?;
    Ok(())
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
    config.mode = "folder".to_string();
    config.folder = folder.to_string();
    config.owner = owner.to_string();
    write_sync_config(&config)?;
    Ok(config)
}

pub fn save_hosted_sync_config(server_url: &str, token: &str) -> Result<SyncConfig> {
    let server_url = server_url.trim().trim_end_matches('/');
    let token = token.trim();
    if server_url.is_empty() {
        bail!("sync server URL is required");
    }
    if !server_url.starts_with("http://") && !server_url.starts_with("https://") {
        bail!("sync server URL must start with http:// or https://");
    }
    if token.is_empty() {
        bail!("sync token is required");
    }
    let mut config = load_sync_config()?;
    config.mode = "hosted".to_string();
    config.server_url = server_url.to_string();
    config.token = token.to_string();
    write_sync_config(&config)?;
    Ok(config)
}

fn hosted_accounts_path(root: &Path) -> PathBuf {
    root.join("accounts.json")
}

fn load_hosted_accounts(root: &Path) -> Result<HostedAccountsFile> {
    let path = hosted_accounts_path(root);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HostedAccountsFile::default()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

fn save_hosted_accounts(root: &Path, file: &HostedAccountsFile) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let path = hosted_accounts_path(root);
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(file)? + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&temp, &path)?;
    Ok(())
}

fn account_token_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn public_account(account: StoredAccount) -> HostedAccount {
    HostedAccount {
        id: account.id,
        name: account.name,
        created_at: account.created_at,
    }
}

pub fn create_hosted_account(root: &Path, name: &str, token: &str) -> Result<HostedAccount> {
    let name = name.trim();
    if name.is_empty() {
        bail!("account name is empty");
    }
    if token.trim().is_empty() {
        bail!("account token is empty");
    }
    let mut file = load_hosted_accounts(root)?;
    let token_hash = account_token_hash(token);
    if file.accounts.iter().any(|account| account.token_hash == token_hash) {
        bail!("an account already uses that token");
    }
    let id = format!("{}-{}", slug(name), &token_hash[..12]);
    if file.accounts.iter().any(|account| account.id == id) {
        bail!("account id already exists");
    }
    let stored = StoredAccount {
        id,
        name: name.to_string(),
        token_hash,
        created_at: now_millis(),
    };
    let account = public_account(stored.clone());
    file.accounts.push(stored);
    save_hosted_accounts(root, &file)?;
    Ok(account)
}

pub fn list_hosted_accounts(root: &Path) -> Result<Vec<HostedAccount>> {
    let mut accounts = load_hosted_accounts(root)?
        .accounts
        .into_iter()
        .map(public_account)
        .collect::<Vec<_>>();
    accounts.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    Ok(accounts)
}

pub fn authenticate_hosted_account(root: &Path, token: &str) -> Result<Option<HostedAccount>> {
    if token.trim().is_empty() {
        return Ok(None);
    }
    let hash = account_token_hash(token);
    Ok(load_hosted_accounts(root)?
        .accounts
        .into_iter()
        .find(|account| account.token_hash == hash)
        .map(public_account))
}

pub fn delete_hosted_account(root: &Path, id: &str) -> Result<bool> {
    let mut file = load_hosted_accounts(root)?;
    let before = file.accounts.len();
    file.accounts.retain(|account| account.id != id);
    if file.accounts.len() == before {
        return Ok(false);
    }
    save_hosted_accounts(root, &file)?;
    let sessions = root.join("users").join(id);
    if sessions.exists() {
        std::fs::remove_dir_all(&sessions).with_context(|| format!("removing {}", sessions.display()))?;
    }
    Ok(true)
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
    if config.mode == "hosted" {
        if config.server_url.trim().is_empty() || config.token.trim().is_empty() {
            return Ok(Vec::new());
        }
        return Ok(hosted_fetch_list(&config.server_url, &config.token).await?.shared);
    }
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

async fn remote_metas_in(folder: &Path, owner_id: &str) -> Result<Vec<RemoteMeta>> {
    let sessions_dir = owner_dir(folder, owner_id).join("sessions");
    let mut entries = match tokio::fs::read_dir(&sessions_dir).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", sessions_dir.display())),
    };
    let mut metas = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".meta.json") {
            continue;
        }
        if let Ok(Some(meta)) = read_json::<RemoteMeta>(&path).await {
            if meta.owner_id == owner_id {
                metas.push(meta);
            }
        }
    }
    metas.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    Ok(metas)
}

pub async fn hosted_list(
    root: &Path,
    account: &HostedAccount,
) -> Result<(Vec<RemoteMeta>, Vec<SharedSession>)> {
    let own = remote_metas_in(root, &account.id).await?;
    let shared = shared_sessions_in(root, Some(&account.id)).await?;
    Ok((own, shared))
}

pub async fn hosted_store_session(
    root: &Path,
    account: &HostedAccount,
    mut meta: RemoteMeta,
    log: &str,
) -> Result<RemoteMeta> {
    if !valid_session_id(&meta.id) {
        bail!("invalid session id");
    }
    meta.owner = account.name.clone();
    meta.owner_id = account.id.clone();
    if meta.updated_at == 0 {
        meta.updated_at = now_millis();
    }
    write_atomic(
        &remote_log_path(root, &account.id, &meta.id),
        log.as_bytes(),
    )
    .await?;
    write_atomic(
        &remote_meta_path(root, &account.id, &meta.id),
        serde_json::to_string_pretty(&meta)?.as_bytes(),
    )
    .await?;
    Ok(meta)
}

pub async fn hosted_read_session(root: &Path, owner_id: &str, session_id: &str) -> Result<String> {
    if !valid_owner_id(owner_id) || !valid_session_id(session_id) {
        bail!("invalid hosted session reference");
    }
    let path = remote_log_path(root, owner_id, session_id);
    tokio::fs::read_to_string(&path)
        .await
        .with_context(|| format!("reading {}", path.display()))
}

fn hosted_base_url(server_url: &str) -> String {
    server_url.trim().trim_end_matches('/').to_string()
}

fn hosted_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .context("building hosted sync client")
}

async fn hosted_fetch_list(server_url: &str, token: &str) -> Result<HostedListResponse> {
    let url = format!("{}/api/sync/hosted/list", hosted_base_url(server_url));
    let response = hosted_client()?
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        bail!("hosted sync list failed ({status}): {text}");
    }
    response.json().await.context("parsing hosted sync list")
}

async fn hosted_fetch_log(
    server_url: &str,
    token: &str,
    owner_id: &str,
    session_id: &str,
) -> Result<String> {
    let url = format!(
        "{}/api/sync/hosted/session/{owner_id}/{session_id}",
        hosted_base_url(server_url)
    );
    let response = hosted_client()?
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        bail!("hosted sync download failed ({status}): {text}");
    }
    response.text().await.context("reading hosted session log")
}

async fn hosted_upload_session(
    server_url: &str,
    token: &str,
    meta: &RemoteMeta,
    log: &str,
) -> Result<()> {
    let url = format!("{}/api/sync/hosted/session", hosted_base_url(server_url));
    let response = hosted_client()?
        .put(&url)
        .bearer_auth(token)
        .json(&serde_json::json!({ "meta": meta, "log": log }))
        .send()
        .await
        .with_context(|| format!("PUT {url}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        bail!("hosted sync upload failed ({status}): {text}");
    }
    Ok(())
}

async fn write_local_log(
    data_dir: &Path,
    session_id: &str,
    log: &[u8],
    updated_at: u64,
) -> Result<()> {
    let local = data_dir
        .join("sessions")
        .join(format!("{session_id}.jsonl"));
    if let Some(parent) = local.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    write_atomic(&local, log).await?;
    set_modified(&local, updated_at)?;
    Ok(())
}

async fn sync_hosted_with(
    data_dir: &Path,
    server_url: &str,
    token: &str,
) -> Result<SyncReport> {
    let remote = hosted_fetch_list(server_url, token).await?;
    let (sessions, mut index) = session::list_sessions(data_dir).await?;
    let mut local: HashMap<String, SessionSummary> = sessions
        .into_iter()
        .map(|summary| (summary.id.clone(), summary))
        .collect();
    let mut remote_own: HashMap<String, RemoteMeta> = remote
        .own
        .into_iter()
        .map(|meta| (meta.id.clone(), meta))
        .collect();
    let mut pushed = 0usize;
    let mut pulled = 0usize;
    let mut unchanged = 0usize;
    let mut index_changed = false;
    let mut touched = HashSet::new();

    for summary in local.values() {
        touched.insert(summary.id.clone());
        if let Some(meta) = remote_own.get(&summary.id) {
            if meta.updated_at > summary.updated_at {
                let log = hosted_fetch_log(server_url, token, &meta.owner_id, &meta.id).await?;
                write_local_log(data_dir, &meta.id, log.as_bytes(), meta.updated_at).await?;
                pulled += 1;
                if meta.title != summary.title || meta.pinned != summary.pinned {
                    index.sessions.insert(
                        summary.id.clone(),
                        SessionMeta {
                            title: Some(meta.title.clone()),
                            pinned: meta.pinned,
                        },
                    );
                    index_changed = true;
                }
            } else if meta.updated_at < summary.updated_at {
                let log = tokio::fs::read_to_string(
                    data_dir.join("sessions").join(format!("{}.jsonl", summary.id)),
                )
                .await?;
                let meta = RemoteMeta::from_summary(&remote.owner, "", summary);
                hosted_upload_session(server_url, token, &meta, &log).await?;
                pushed += 1;
            } else {
                unchanged += 1;
            }
        } else {
            let log = tokio::fs::read_to_string(
                data_dir.join("sessions").join(format!("{}.jsonl", summary.id)),
            )
            .await?;
            let meta = RemoteMeta::from_summary(&remote.owner, "", summary);
            hosted_upload_session(server_url, token, &meta, &log).await?;
            pushed += 1;
        }
    }

    for remote_meta in remote_own.values() {
        if touched.contains(&remote_meta.id) || !valid_session_id(&remote_meta.id) {
            continue;
        }
        let log = hosted_fetch_log(server_url, token, &remote_meta.owner_id, &remote_meta.id).await?;
        write_local_log(data_dir, &remote_meta.id, log.as_bytes(), remote_meta.updated_at).await?;
        pulled += 1;
        index.sessions.insert(
            remote_meta.id.clone(),
            SessionMeta {
                title: Some(remote_meta.title.clone()),
                pinned: remote_meta.pinned,
            },
        );
        index_changed = true;
        local.insert(
            remote_meta.id.clone(),
            SessionSummary {
                id: remote_meta.id.clone(),
                title: remote_meta.title.clone(),
                model: remote_meta.model.clone(),
                created_at: 0,
                updated_at: remote_meta.updated_at,
                pinned: remote_meta.pinned,
                message_count: remote_meta.message_count,
                workspace: remote_meta.workspace.clone(),
                workspace_name: remote_meta.workspace_name.clone(),
            },
        );
    }
    if index_changed {
        index.save(data_dir).await?;
    }
    let synced_at = now_millis();
    Ok(SyncReport {
        owner: remote.owner,
        folder: server_url.to_string(),
        pushed,
        pulled,
        unchanged,
        shared: remote.shared,
        synced_at,
    })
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
    if config.mode == "hosted" {
        if config.server_url.trim().is_empty() || config.token.trim().is_empty() {
            bail!("hosted sync server URL and token are required");
        }
        let report = sync_hosted_with(data_dir, &config.server_url, &config.token).await?;
        config.owner = report.owner.clone();
        config.last_sync_at = report.synced_at;
        write_sync_config(&config)?;
        return Ok(report);
    }
    if config.folder.trim().is_empty() {
        bail!("sync folder is not configured");
    }
    if config.owner.trim().is_empty() {
        bail!("owner name is required when sync is enabled");
    }
    let folder = expand_home(&config.folder);
    let report = sync_with(data_dir, &folder, config.owner.trim()).await?;
    config.last_sync_at = report.synced_at;
    write_sync_config(&config)?;
    Ok(report)
}

async fn import_shared_session_data(
    data_dir: &Path,
    model: &str,
    title: &str,
    owner: &str,
    log: &[u8],
    updated_at: u64,
) -> Result<SessionSummary> {
    let copy = Session::create(data_dir, model).await?;
    write_atomic(copy.path(), log).await?;
    set_modified(copy.path(), updated_at)?;
    let mut index = SessionIndex::load(data_dir).await?;
    index.sessions.insert(
        copy.id.clone(),
        SessionMeta {
            title: Some(format!("{title} — shared by {owner}")),
            pinned: false,
        },
    );
    index.save(data_dir).await?;
    let index = SessionIndex::load(data_dir).await?;
    let session = Session::open(data_dir, &copy.id).await?;
    session.summary(data_dir, &index).await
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
    let log = tokio::fs::read(remote_log_path(folder, owner_id, session_id))
        .await
        .with_context(|| format!("reading shared session {session_id}"))?;
    import_shared_session_data(
        data_dir,
        &meta.model,
        &meta.title,
        &meta.owner,
        &log,
        meta.updated_at,
    )
    .await
}

pub async fn import_shared_session(
    data_dir: &Path,
    owner_id: &str,
    session_id: &str,
) -> Result<SessionSummary> {
    let config = load_sync_config()?;
    if config.mode == "hosted" {
        if !valid_owner_id(owner_id) || !valid_session_id(session_id) {
            bail!("invalid shared session reference");
        }
        if config.server_url.trim().is_empty() || config.token.trim().is_empty() {
            bail!("hosted sync server URL and token are required");
        }
        let remote = hosted_fetch_list(&config.server_url, &config.token).await?;
        let shared = remote
            .shared
            .into_iter()
            .find(|session| session.owner_id == owner_id && session.id == session_id)
            .with_context(|| format!("shared session not found: {session_id}"))?;
        let log = hosted_fetch_log(&config.server_url, &config.token, owner_id, session_id).await?;
        return import_shared_session_data(
            data_dir,
            &shared.model,
            &shared.title,
            &shared.owner,
            log.as_bytes(),
            shared.updated_at,
        )
        .await;
    }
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

    #[tokio::test]
    async fn hosted_accounts_authenticate_and_share_sessions() {
        let root = tempfile::tempdir().unwrap();
        let alice = create_hosted_account(root.path(), "Alice", "alice-token").unwrap();
        assert!(authenticate_hosted_account(root.path(), "alice-token").unwrap().is_some());
        assert!(authenticate_hosted_account(root.path(), "wrong-token").unwrap().is_none());

        let source = tempfile::tempdir().unwrap();
        let summary = session_with_message(source.path(), "hosted prompt").await;
        let meta = RemoteMeta::from_summary(&alice.name, &alice.id, &summary);
        let log = std::fs::read_to_string(
            source.path().join("sessions").join(format!("{}.jsonl", summary.id)),
        )
        .unwrap();
        hosted_store_session(root.path(), &alice, meta, &log).await.unwrap();
        let (own, shared) = hosted_list(root.path(), &alice).await.unwrap();
        assert_eq!(own.len(), 1);
        assert!(shared.is_empty());

        let bob = create_hosted_account(root.path(), "Bob", "bob-token").unwrap();
        let (own_bob, shared_bob) = hosted_list(root.path(), &bob).await.unwrap();
        assert!(own_bob.is_empty());
        assert_eq!(shared_bob.len(), 1);
        assert_eq!(shared_bob[0].owner, "Alice");
        let read = hosted_read_session(root.path(), &alice.id, &summary.id).await.unwrap();
        assert_eq!(read, log);

        assert!(delete_hosted_account(root.path(), &alice.id).unwrap());
        assert!(authenticate_hosted_account(root.path(), "alice-token").unwrap().is_none());
    }
}
