//! Custom OpenAI-compatible provider manager shared by Altair Native and Deneb.
//! Providers and models live in models.json; API keys live in the desktop
//! Secret Service (secret-tool) and are materialized into the configured
//! api_key_env for the current process.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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

fn env_name(provider: &str) -> String {
    let mut out = String::from("CUSTOM_");
    for ch in provider.chars() {
        if ch.is_ascii_alphanumeric() { out.push(ch.to_ascii_uppercase()); }
        else { out.push('_'); }
    }
    out.push_str("_KEY");
    out
}

fn secret_tool(args: &[&str], input: Option<&str>) -> Result<String> {
    let mut command = Command::new("secret-tool");
    command.args(args);
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().context("starting secret-tool")?;
    if let Some(value) = input {
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(value.as_bytes())?;
        }
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("secret-tool failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { out.push(ch.to_ascii_lowercase()); }
        else if !out.ends_with('-') { out.push('-'); }
    }
    out.trim_matches('-').to_string()
}

pub fn keychain_get(provider: &str) -> Option<String> {
    secret_tool(&["lookup", "service", KEYCHAIN_SERVICE, "provider", provider], None).ok().filter(|v| !v.is_empty())
}

pub fn keychain_set(provider: &str, secret: &str) -> Result<()> {
    let label = format!("Sirius Harness provider: {provider}");
    secret_tool(&["store", "--label", &label, "service", KEYCHAIN_SERVICE, "provider", provider], Some(secret)).map(|_| ())
}

pub fn keychain_clear(provider: &str) {
    let _ = secret_tool(&["clear", "service", KEYCHAIN_SERVICE, "provider", provider], None);
}

pub fn preload_keychain(path: &Path) {
    if let Ok(Some(registry)) = crate::registry::load(path) {
        for profile in registry.models.values() {
            let Some(provider) = profile.provider.as_deref() else { continue };
            if !profile.api_key_env.as_deref().unwrap_or("").starts_with("CUSTOM_") { continue; }
            if let Some(secret) = keychain_get(provider) {
                if let Some(name) = profile.api_key_env.as_deref() {
                    std::env::set_var(name, secret);
                }
            }
        }
    }
}

pub fn list(path: &Path) -> Result<Vec<ManagedProvider>> {
    if !path.exists() { return Ok(Vec::new()); }
    let root: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let Some(models) = root.get("models").and_then(Value::as_object) else { return Ok(Vec::new()); };
    let mut providers: Vec<ManagedProvider> = Vec::new();
    for profile in models.values() {
        let Some(id) = profile.get("provider").and_then(Value::as_str) else { continue };
        let Some(display_name) = profile.get("provider_name").and_then(Value::as_str) else { continue };
        let idx = match providers.iter().position(|p| p.id == id) {
            Some(idx) => idx,
            None => {
                providers.push(ManagedProvider {
                    id: id.to_string(),
                    display_name: display_name.to_string(),
                    base_url: profile.get("endpoint").and_then(Value::as_str).unwrap_or("").to_string(),
                    api: profile.get("api").and_then(Value::as_str).unwrap_or("openai-completions").to_string(),
                    api_key_env: profile.get("api_key_env").and_then(Value::as_str).unwrap_or("").to_string(),
                    key_present: keychain_get(id).is_some(),
                    models: Vec::new(),
                });
                providers.len() - 1
            }
        };
        providers[idx].models.push(ManagedModel {
            id: profile.get("model").and_then(Value::as_str).unwrap_or("").to_string(),
            name: profile.get("model_name").and_then(Value::as_str).unwrap_or("").to_string(),
            context_window: profile.get("context_limit").and_then(Value::as_u64).map(|v| v as usize),
            max_tokens: profile.get("max_tokens").and_then(Value::as_u64).map(|v| v as u32),
        });
    }
    providers.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(providers)
}

pub fn save(path: &Path, provider: &ManagedProvider, key: Option<&str>) -> Result<()> {
    if provider.id.trim().is_empty() { bail!("provider id is required"); }
    if provider.base_url.trim().is_empty() { bail!("base URL is required"); }
    if provider.models.is_empty() { bail!("at least one model is required"); }
    if provider.models.iter().any(|m| m.id.trim().is_empty()) { bail!("model id is required"); }
    if let Some(key) = key.filter(|v| !v.trim().is_empty()) { keychain_set(&provider.id, key)?; }
    let env = if provider.api_key_env.is_empty() { env_name(&provider.id) } else { provider.api_key_env.clone() };
    if let Some(key) = key.filter(|v| !v.trim().is_empty()) { std::env::set_var(&env, key); }
    let mut root: Value = if path.exists() {
        serde_json::from_str(&std::fs::read_to_string(path)?)?
    } else {
        json!({ "default": provider.id, "models": {} })
    };
    let models = root.get_mut("models").and_then(Value::as_object_mut).context("models.json has no models object")?;
    let prefix = format!("{}/", provider.id);
    models.retain(|name, profile| {
        let same_provider = profile.get("provider").and_then(Value::as_str) == Some(provider.id.as_str());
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
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let text = serde_json::to_string_pretty(&root)?;
    std::fs::write(path, text + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn remove(path: &Path, provider: &str) -> Result<()> {
    if !path.exists() { return Ok(()); }
    let mut root: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    if let Some(models) = root.get_mut("models").and_then(Value::as_object_mut) {
        models.retain(|_, profile| {
            !(profile.get("provider").and_then(Value::as_str) == Some(provider) && profile.get("provider_name").is_some())
        });
    }
    std::fs::write(path, serde_json::to_string_pretty(&root)? + "\n")?;
    keychain_clear(provider);
    Ok(())
}
