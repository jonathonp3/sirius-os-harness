//! Custom OpenAI-compatible provider manager shared by Altair Native and Deneb.
//! Providers and models live in models.json; API keys live in the desktop
//! Secret Service (secret-tool) and are materialized into the configured
//! api_key_env for the current process.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const KEYCHAIN_SERVICE: &str = "sirius-harness-provider";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedModel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub context_window: Option<usize>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedProvider {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    pub api: String,
    pub api_key_env: String,
    pub key_present: bool,
    pub models: Vec<ManagedModel>,
}

fn secret_file_value(path: &Path, name: &str) -> Option<String> {
    let secrets = path.parent()?.join("secrets.env");
    let text = std::fs::read_to_string(secrets).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == name {
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn env_name(provider: &str) -> String {
    let mut out = String::from("CUSTOM_");
    for ch in provider.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    out.push_str("_KEY");
    out
}

fn secret_tool(args: &[&str], input: Option<&str>) -> Result<String> {
    let mut command = Command::new("secret-tool");
    command.args(args);
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().context("starting secret-tool")?;
    if let Some(value) = input {
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(value.as_bytes())?;
        }
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "secret-tool failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn normalize_secret(value: &str) -> String {
    let mut value = value.trim().trim_matches('"').trim_matches('\'').trim();
    if let Some(rest) = value.strip_prefix("export ") {
        value = rest.trim();
    }
    if let Some((name, secret)) = value.split_once('=') {
        if name.to_ascii_uppercase().contains("API_KEY")
            || name.to_ascii_uppercase().contains("TOKEN")
        {
            value = secret.trim().trim_matches('"').trim_matches('\'');
        }
    }
    value.to_string()
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

pub fn keychain_get(provider: &str) -> Option<String> {
    secret_tool(
        &["lookup", "service", KEYCHAIN_SERVICE, "provider", provider],
        None,
    )
    .ok()
    .map(|value| normalize_secret(&value))
    .filter(|value| !value.is_empty())
}

pub fn keychain_set(provider: &str, secret: &str) -> Result<()> {
    let secret = normalize_secret(secret);
    if secret.is_empty() {
        bail!("API key is empty");
    }
    let label = format!("Sirius Harness provider: {provider}");
    secret_tool(
        &[
            "store",
            "--label",
            &label,
            "service",
            KEYCHAIN_SERVICE,
            "provider",
            provider,
        ],
        Some(&secret),
    )
    .map(|_| ())
}

pub fn keychain_clear(provider: &str) {
    let _ = secret_tool(
        &["clear", "service", KEYCHAIN_SERVICE, "provider", provider],
        None,
    );
}

pub fn preload_keychain(path: &Path) {
    if let Ok(Some(registry)) = crate::registry::load(path) {
        for profile in registry.models.values() {
            let Some(provider) = profile.provider.as_deref() else {
                continue;
            };
            if !profile
                .api_key_env
                .as_deref()
                .unwrap_or("")
                .starts_with("CUSTOM_")
            {
                continue;
            }
            if let Some(secret) = keychain_get(provider) {
                if let Some(name) = profile.api_key_env.as_deref() {
                    std::env::set_var(name, secret);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredModel {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub context_window: Option<usize>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ProviderOrderEntry {
    id: String,
    #[serde(default)]
    models: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ProviderOrder {
    #[serde(default)]
    providers: Vec<ProviderOrderEntry>,
}

fn order_path(path: &Path) -> std::path::PathBuf {
    path.parent()
        .unwrap_or_else(|| Path::new("."))
        .join("provider-order.json")
}

fn load_order(path: &Path) -> ProviderOrder {
    std::fs::read_to_string(order_path(path))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_order(path: &Path, order: &ProviderOrder) {
    let target = order_path(path);
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(order) {
        let _ = std::fs::write(target, text + "\n");
    }
}

pub async fn discover(base_url: &str, key: Option<&str>) -> Result<Vec<DiscoveredModel>> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let mut request = client.get(&url).header("Accept", "application/json");
    if let Some(key) = key.filter(|value| !value.trim().is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request.send().await.context("requesting model list")?;
    if !response.status().is_success() {
        bail!(
            "model discovery failed: HTTP {} {}",
            response.status(),
            response.text().await.unwrap_or_default()
        );
    }
    let value: Value = response.json().await.context("parsing model list")?;
    let entries = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.get("models").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();
    let mut models = Vec::new();
    for entry in entries {
        let id = entry
            .get("id")
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if id.is_empty() {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let context_window = entry
            .get("context_length")
            .or_else(|| entry.get("context_window"))
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let max_tokens = entry
            .get("max_tokens")
            .or_else(|| entry.get("max_output_tokens"))
            .and_then(Value::as_u64)
            .map(|v| v as u32);
        models.push(DiscoveredModel {
            id,
            name,
            context_window,
            max_tokens,
        });
    }
    Ok(models)
}

pub fn set_order(path: &Path, providers: &[(String, Vec<String>)]) -> Result<()> {
    let mut order = load_order(path);
    let mut ordered = Vec::new();
    for (id, models) in providers {
        ordered.push(ProviderOrderEntry {
            id: id.clone(),
            models: models.clone(),
        });
    }
    for entry in order.providers.drain(..) {
        if !ordered.iter().any(|item| item.id == entry.id) {
            ordered.push(entry);
        }
    }
    order.providers = ordered;
    save_order(path, &order);
    Ok(())
}

pub fn order_rank(path: &Path, provider: &str, model: &str) -> (usize, usize) {
    let order = load_order(path);
    let provider_rank = order
        .providers
        .iter()
        .position(|entry| entry.id == provider)
        .unwrap_or(usize::MAX);
    let model_rank = order
        .providers
        .iter()
        .find(|entry| entry.id == provider)
        .and_then(|entry| entry.models.iter().position(|id| id == model))
        .unwrap_or(usize::MAX);
    (provider_rank, model_rank)
}

pub fn list(path: &Path) -> Result<Vec<ManagedProvider>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let root: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let Some(models) = root.get("models").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut providers: Vec<ManagedProvider> = Vec::new();
    for profile in models.values() {
        let Some(id) = profile.get("provider").and_then(Value::as_str) else {
            continue;
        };
        let Some(display_name) = profile.get("provider_name").and_then(Value::as_str) else {
            continue;
        };
        let idx = match providers.iter().position(|p| p.id == id) {
            Some(idx) => idx,
            None => {
                providers.push(ManagedProvider {
                    id: id.to_string(),
                    display_name: display_name.to_string(),
                    base_url: profile
                        .get("endpoint")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    api: profile
                        .get("api")
                        .and_then(Value::as_str)
                        .unwrap_or("openai-completions")
                        .to_string(),
                    api_key_env: profile
                        .get("api_key_env")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    key_present: {
                        let declared = profile
                            .get("api_key_env")
                            .and_then(Value::as_str)
                            .filter(|value| !value.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| env_name(id));
                        keychain_get(id).is_some()
                            || std::env::var(&declared)
                                .ok()
                                .filter(|value| !value.trim().is_empty())
                                .is_some()
                            || secret_file_value(path, &declared).is_some()
                    },
                    models: Vec::new(),
                });
                providers.len() - 1
            }
        };
        providers[idx].models.push(ManagedModel {
            id: profile
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            name: profile
                .get("model_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            context_window: profile
                .get("context_limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize),
            max_tokens: profile
                .get("max_tokens")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
        });
    }
    let order = load_order(path);
    let mut ranked: HashMap<String, usize> = HashMap::new();
    for (index, entry) in order.providers.iter().enumerate() {
        ranked.insert(entry.id.clone(), index);
    }
    providers.sort_by_key(|provider| {
        (
            ranked.get(&provider.id).copied().unwrap_or(usize::MAX),
            provider.id.clone(),
        )
    });
    for provider in &mut providers {
        let model_order: HashMap<String, usize> = order
            .providers
            .iter()
            .find(|entry| entry.id == provider.id)
            .map(|entry| {
                entry
                    .models
                    .iter()
                    .enumerate()
                    .map(|(index, id)| (id.clone(), index))
                    .collect()
            })
            .unwrap_or_default();
        provider.models.sort_by_key(|model| {
            (
                model_order.get(&model.id).copied().unwrap_or(usize::MAX),
                model.id.clone(),
            )
        });
    }
    Ok(providers)
}

fn backup_registry(path: &Path) -> Option<std::path::PathBuf> {
    if !path.exists() {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let backup = path.with_extension(format!("json.bak-{stamp}"));
    std::fs::copy(path, &backup).ok()?;
    Some(backup)
}

fn audit(path: &Path, action: &str, provider: &str, removed: usize, backup: Option<&Path>) {
    let log = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("provider-audit.log");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0);
    let backup = backup
        .map(|value| value.display().to_string())
        .unwrap_or_else(|| "-".into());
    let line = format!("{stamp}\t{action}\t{provider}\tremoved={removed}\tbackup={backup}\n");
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn save(path: &Path, provider: &ManagedProvider, key: Option<&str>) -> Result<()> {
    if provider.id.trim().is_empty() {
        bail!("provider id is required");
    }
    if provider.base_url.trim().is_empty() {
        bail!("base URL is required");
    }
    if provider.models.is_empty() {
        bail!("at least one model is required");
    }
    if provider.models.iter().any(|m| m.id.trim().is_empty()) {
        bail!("model id is required");
    }
    let mut key = key.map(normalize_secret).filter(|value| !value.is_empty());
    if key.is_none() {
        key = list(path).ok().and_then(|providers| {
            providers
                .into_iter()
                .find(|existing| {
                    existing.id != provider.id
                        && existing.key_present
                        && existing.base_url.trim_end_matches('/')
                            == provider.base_url.trim_end_matches('/')
                })
                .and_then(|existing| keychain_get(&existing.id))
        });
    }
    if let Some(key) = key.as_deref() {
        keychain_set(&provider.id, key)?;
    }
    let env = if provider.api_key_env.is_empty() {
        env_name(&provider.id)
    } else {
        provider.api_key_env.clone()
    };
    if let Some(key) = key.as_deref() {
        std::env::set_var(&env, key);
    }
    let mut root: Value = if path.exists() {
        serde_json::from_str(&std::fs::read_to_string(path)?)?
    } else {
        json!({ "default": provider.id, "models": {} })
    };
    let backup = backup_registry(path);
    let before = root
        .get("models")
        .and_then(Value::as_object)
        .map(|models| models.len())
        .unwrap_or(0);
    let models = root
        .get_mut("models")
        .and_then(Value::as_object_mut)
        .context("models.json has no models object")?;
    let prefix = format!("{}/", provider.id);
    models.retain(|name, profile| {
        let same_provider =
            profile.get("provider").and_then(Value::as_str) == Some(provider.id.as_str());
        let managed = profile.get("provider_name").is_some();
        !(same_provider && managed && name.starts_with(&prefix))
    });
    for model in &provider.models {
        let id = slug(model.id.trim());
        let key_name = format!("{}{}", prefix, id);
        models.insert(key_name, json!({
            "provider": provider.id,
            "provider_name": provider.display_name,
            "model": model.id,
            "model_name": if model.name.is_empty() { model.id.clone() } else { model.name.clone() },
            "endpoint": provider.base_url,
            "api_key_env": env,
            "api": provider.api,
            "context_limit": model.context_window.unwrap_or(131072),
            "max_tokens": model.max_tokens.unwrap_or(8192),
            "tool_policy": "full",
            "temperature": 0.6
        }));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let after = root
        .get("models")
        .and_then(Value::as_object)
        .map(|models| models.len())
        .unwrap_or(0);
    audit(
        path,
        "save",
        &provider.id,
        before.saturating_sub(after),
        backup.as_deref(),
    );
    let text = serde_json::to_string_pretty(&root)?;
    std::fs::write(path, text + "\n")?;
    let mut order = load_order(path);
    if !order.providers.iter().any(|entry| entry.id == provider.id) {
        order.providers.push(ProviderOrderEntry {
            id: provider.id.clone(),
            models: Vec::new(),
        });
    }
    if let Some(entry) = order
        .providers
        .iter_mut()
        .find(|entry| entry.id == provider.id)
    {
        entry.models = provider
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect();
    }
    save_order(path, &order);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn remove(path: &Path, provider: &str) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let mut root: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let backup = backup_registry(path);
    let before = root
        .get("models")
        .and_then(Value::as_object)
        .map(|models| models.len())
        .unwrap_or(0);
    let mut replacement = None;
    let default_name = root
        .get("default")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(models) = root.get_mut("models").and_then(Value::as_object_mut) {
        models.retain(|_, profile| {
            !(profile.get("provider").and_then(Value::as_str) == Some(provider)
                && profile.get("provider_name").is_some())
        });
        if let Some(default) = default_name.as_deref() {
            if !models.contains_key(default) {
                replacement = models.keys().next().cloned();
            }
        }
    }
    if let Some(replacement) = replacement {
        root["default"] = Value::String(replacement);
    }
    let after = root
        .get("models")
        .and_then(Value::as_object)
        .map(|models| models.len())
        .unwrap_or(0);
    audit(
        path,
        "remove",
        provider,
        before.saturating_sub(after),
        backup.as_deref(),
    );
    std::fs::write(path, serde_json::to_string_pretty(&root)? + "\n")?;
    let mut order = load_order(path);
    order.providers.retain(|entry| entry.id != provider);
    save_order(path, &order);
    keychain_clear(provider);
    Ok(())
}
