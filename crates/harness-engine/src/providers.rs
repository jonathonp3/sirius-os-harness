//! Built-in local and OpenAI-compatible provider profiles.
//! Secrets are read from the environment or a 0600 secrets file; never from provider.json.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub id: &'static str,
    pub label: &'static str,
    pub endpoint: &'static str,
    pub model: &'static str,
    pub context_limit: usize,
    pub max_tokens: u32,
    pub key_env: Option<&'static str>,
}

pub const LOCAL: Spec = Spec {
    id: "local",
    label: "Local llama.cpp",
    endpoint: "",
    model: "",
    context_limit: 32_768,
    max_tokens: crate::agent::DEFAULT_MAX_TOKENS,
    key_env: None,
};

pub const PROVIDERS: &[Spec] = &[
    LOCAL,
    Spec {
        id: "deepseek",
        label: "DeepSeek API",
        endpoint: "https://api.deepseek.com",
        model: "deepseek-chat",
        context_limit: 65_536,
        max_tokens: 4096,
        key_env: Some("DEEPSEEK_API_KEY"),
    },
    Spec {
        id: "kimi",
        label: "Kimi API",
        endpoint: "https://api.moonshot.ai/v1",
        model: "kimi-k3",
        context_limit: 131_072,
        max_tokens: 4096,
        key_env: Some("MOONSHOT_API_KEY"),
    },
    Spec {
        id: "openai",
        label: "OpenAI ChatGPT",
        endpoint: "https://api.openai.com/v1",
        model: "gpt-4o",
        context_limit: 128_000,
        max_tokens: 4096,
        key_env: Some("OPENAI_API_KEY"),
    },
    Spec {
        id: "openrouter",
        label: "OpenRouter",
        endpoint: "https://openrouter.ai/api/v1",
        model: "openrouter/auto",
        context_limit: 200_000,
        max_tokens: 4096,
        key_env: Some("OPENROUTER_API_KEY"),
    },
    Spec {
        id: "gemini",
        label: "Google Gemini",
        endpoint: "https://generativelanguage.googleapis.com/v1beta/openai",
        model: "gemini-2.5-pro",
        context_limit: 1_048_576,
        max_tokens: 8192,
        key_env: Some("GEMINI_API_KEY"),
    },
    Spec {
        id: "grok",
        label: "xAI Grok",
        endpoint: "https://api.x.ai/v1",
        model: "grok-4",
        context_limit: 131_072,
        max_tokens: 8192,
        key_env: Some("XAI_API_KEY"),
    },
    Spec {
        id: "custom",
        label: "Custom OpenAI-compatible",
        endpoint: "",
        model: "",
        context_limit: 32_768,
        max_tokens: 4096,
        key_env: None,
    },
];

impl Spec {
    /// Sampling temperature this provider's API expects.
    ///
    /// Kimi rejects a 0.0 temperature for chat completions; every other
    /// provider runs deterministically by default so tool JSON stays parseable.
    /// Both Altair and the Deneb/Lyra backend read the rule from here,
    /// so the two cannot disagree about the same provider.
    pub fn temperature(&self) -> f32 {
        if self.id == "kimi" {
            1.0
        } else {
            crate::agent::DEFAULT_TEMPERATURE
        }
    }
}

/// The sampling and window values an app must use for a provider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Defaults {
    pub max_tokens: u32,
    pub temperature: f32,
    pub context_limit: usize,
}

impl Spec {
    /// Resolve this provider's defaults against a profile.
    ///
    /// Both Altair and the Deneb/Lyra backend build their config from
    /// here, so the profile override order — and `HARNESS_CONTEXT_LIMIT` — is
    /// defined once instead of in each app.
    pub fn defaults_with(&self, profile: Option<&crate::registry::Profile>) -> Defaults {
        let context_override = std::env::var("HARNESS_CONTEXT_LIMIT")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value >= 512);
        Defaults {
            max_tokens: profile
                .and_then(|profile| profile.max_tokens)
                .unwrap_or(self.max_tokens),
            temperature: profile
                .and_then(|profile| profile.temperature)
                .unwrap_or_else(|| self.temperature()),
            context_limit: context_override
                .or_else(|| profile.and_then(|profile| profile.context_limit))
                .unwrap_or(self.context_limit),
        }
    }
}

pub fn spec(id: &str) -> Option<Spec> {
    PROVIDERS.iter().copied().find(|provider| provider.id == id)
}

/// Resolve the provider spec for a profile.
///
/// `fallback` lets a remote-only app default to its usual provider while a
/// local-first app can fall back to `custom`.
pub fn profile_spec_with(profile: &crate::registry::Profile, fallback: Spec) -> Spec {
    profile
        .provider
        .as_deref()
        .and_then(spec)
        .or_else(|| {
            PROVIDERS.iter().copied().find(|spec| {
                spec.id != "local" && profile.endpoint.as_deref() == Some(spec.endpoint)
            })
        })
        .unwrap_or(fallback)
}

/// Resolve the API key for a profile through the engine's key lookup.
pub fn profile_api_key_with(profile: &crate::registry::Profile, fallback: Spec) -> Option<String> {
    let spec = profile_spec_with(profile, fallback);
    api_key_with(&spec, profile.api_key_env.as_deref())
        .ok()
        .flatten()
}

fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("HARNESS_PROVIDER_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(crate::config_root())
}

fn remote_opt_in_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("remote-opt-in"))
}

fn remote_stop_local_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("remote-stop-local"))
}

/// Whether this app has explicitly allowed remote providers.
///
/// Local-only mode is the default. The marker lives in the app's provider
/// directory, so Lyra's choice does not silently unlock remote providers in
/// another app.
pub fn remote_opt_in() -> bool {
    remote_opt_in_path()
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|value| matches!(value.trim(), "on" | "true" | "1"))
        .unwrap_or(false)
}

pub fn set_remote_opt_in(enabled: bool) -> Result<()> {
    let path = remote_opt_in_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, if enabled { "on\n" } else { "off\n" })
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Whether remote mode should stop the local llama-server while it is active.
pub fn stop_local_when_remote() -> bool {
    remote_stop_local_path()
        .map(|path| path.is_file())
        .unwrap_or(false)
}

pub fn set_stop_local_when_remote(enabled: bool) -> Result<()> {
    let path = remote_stop_local_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if enabled {
        std::fs::write(&path, "1\n")?;
    } else if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

pub fn profile_spec(profile: &crate::registry::Profile) -> Spec {
    profile_spec_with(profile, spec("custom").expect("custom provider"))
}

pub fn profile_api_key(profile: &crate::registry::Profile) -> Result<Option<String>> {
    let spec = profile_spec(profile);
    api_key_with(&spec, profile.api_key_env.as_deref())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub ok: bool,
    pub endpoint: String,
    pub model: String,
    pub key_present: bool,
    pub latency_ms: u64,
    pub message: String,
}

/// Validate a remote OpenAI-compatible endpoint with a minimal non-streaming
/// chat completion. This exercises the same endpoint, model, and key that real
/// chat requests use.
pub async fn test_connection(
    endpoint: &str,
    model: &str,
    api_key: Option<&str>,
    require_key: bool,
    temperature: f32,
) -> Result<ProviderTestResult> {
    let endpoint = endpoint.trim().trim_end_matches('/');
    let model = model.trim();
    if endpoint.is_empty() {
        bail!("provider endpoint is required");
    }
    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        bail!("provider endpoint must start with http:// or https://");
    }
    if model.is_empty() {
        bail!("provider model is required");
    }
    if require_key && api_key.map(|key| key.trim().is_empty()).unwrap_or(true) {
        bail!("missing API key for the remote provider");
    }
    let url = if endpoint.ends_with("/v1") || endpoint.ends_with("/openai") {
        format!("{endpoint}/chat/completions")
    } else {
        format!("{endpoint}/v1/chat/completions")
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .build()
        .context("building provider test client")?;
    let mut request = client
        .post(&url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "model": model,
            "messages": [{"role": "user", "content": "Reply with OK."}],
            "max_tokens": 4,
            "temperature": temperature,
            "stream": false,
        }));
    if let Some(key) = api_key.filter(|key| !key.trim().is_empty()) {
        request = request.bearer_auth(key);
    }
    let started = Instant::now();
    let response = request.send().await.with_context(|| format!("POST {url}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail: String = text.chars().take(500).collect();
        bail!("provider returned HTTP {status}: {}", detail.trim());
    }
    let value: serde_json::Value =
        serde_json::from_str(&text).context("provider did not return JSON")?;
    if let Some(error) = value.get("error") {
        bail!("provider returned an error: {error}");
    }
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim();
    let usage = value
        .pointer("/usage/total_tokens")
        .and_then(serde_json::Value::as_u64);
    let mut message = if content.is_empty() {
        "provider responded successfully".to_string()
    } else {
        format!("provider replied: {content}")
    };
    if let Some(tokens) = usage {
        message.push_str(&format!(" ({tokens} tokens)"));
    }
    Ok(ProviderTestResult {
        ok: true,
        endpoint: endpoint.to_string(),
        model: model.to_string(),
        key_present: api_key.is_some_and(|key| !key.trim().is_empty()),
        latency_ms: started.elapsed().as_millis() as u64,
        message,
    })
}

pub fn selection_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("provider.json"))
}

/// Secret files, in priority order.
///
/// One canonical file holds the family's API keys: they are account-level, not
/// per-app, so a rotation happens once instead of in every app's directory. The
/// per-app files predate that and stay readable as fallbacks, which keeps an
/// existing install working; `HARNESS_SECRETS` still pins a single file.
pub fn secrets_paths() -> Result<Vec<PathBuf>> {
    if let Some(path) = std::env::var_os("HARNESS_SECRETS") {
        // Explicit override: this file and nothing else. Tests rely on it, and
        // an install whose keys live elsewhere can pin them.
        return Ok(vec![PathBuf::from(path)]);
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    push_secret_path(&mut paths, crate::config_root().join("secrets.env"));
    push_secret_path(&mut paths, config_dir()?.join("secrets.env"));
    let config_home = crate::config_home();
    for app in ["altair", "deneb"] {
        push_secret_path(&mut paths, config_home.join(app).join("secrets.env"));
    }
    Ok(paths)
}

fn push_secret_path(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

pub fn secrets_path() -> Result<PathBuf> {
    let paths = secrets_paths()?;
    Ok(paths
        .iter()
        .find(|path| path.exists())
        .cloned()
        .unwrap_or_else(|| paths[0].clone()))
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Selection {
    #[serde(default)]
    active: String,
}

pub fn active() -> Result<String> {
    let path = selection_path()?;
    if !path.exists() {
        return Ok("local".to_string());
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let selection: Selection = serde_json::from_str(&text)
        .with_context(|| format!("parsing {}", path.display()))?;
    if spec(&selection.active).is_some() {
        Ok(selection.active)
    } else {
        Ok("local".to_string())
    }
}

pub fn select(id: &str) -> Result<()> {
    let Some(provider) = spec(id) else {
        bail!("unknown provider `{id}`");
    };
    let dir = config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = selection_path()?;
    let selection = Selection { active: provider.id.to_string() };
    let text = serde_json::to_string_pretty(&selection)?;
    std::fs::write(&path, format!("{text}\n"))?;
    Ok(())
}

fn read_secret_path(path: &Path, key: &str) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            bail!("{} must not be readable by group or others; use chmod 600", path.display());
        }
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {}", path.display()))?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((name, value)) = line.split_once('=') {
            if name.trim() == key {
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return Ok(Some(value.to_string()));
                }
            }
        }
    }
    Ok(None)
}

fn read_secret_file(key: &str) -> Result<Option<String>> {
    for path in secrets_paths()? {
        if let Some(value) = read_secret_path(&path, key)? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub fn api_key(provider: &Spec) -> Result<Option<String>> {
    api_key_with(provider, None)
}

/// Look a provider's key up, optionally under an explicit variable name first.
///
/// Every app resolves keys through here so they read the same files: the
/// canonical `secrets.env`, then the per-app fallbacks, then the keychain.
/// `HARNESS_SECRETS` pins one file and disables the keychain, which is what the
/// tests use to stay independent of the machine's real credentials.
pub fn api_key_with(provider: &Spec, explicit_env: Option<&str>) -> Result<Option<String>> {
    let mut names: Vec<&str> = Vec::new();
    if let Some(name) = explicit_env {
        names.push(name);
    }
    if let Some(key) = provider.key_env {
        let aliases: &[&str] = match provider.id {
            "openai" => &["OPENAI_API_KEY", "CHATGPT_KEY"],
            "gemini" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            "grok" => &["XAI_API_KEY", "GROK_API_KEY"],
            _ => &[key],
        };
        for alias in aliases {
            if !names.contains(alias) {
                names.push(alias);
            }
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    // Files win over inherited environment variables: a stale shell export
    // must not silently override the key the user manages in the secrets file.
    for key in &names {
        if let Some(value) = read_secret_file(key)? {
            return Ok(Some(value));
        }
    }
    for key in &names {
        if let Ok(value) = std::env::var(key) {
            if !value.trim().is_empty() {
                return Ok(Some(value.trim().to_string()));
            }
        }
    }
    if std::env::var_os("HARNESS_SECRETS").is_none() {
        if let Some(value) = crate::provider_manager::keychain_get(provider.id) {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub fn key_present(provider: &Spec) -> bool {
    provider.key_env.is_none() || api_key(provider).ok().flatten().is_some()
}

#[cfg(test)]
mod temperature_tests {
    use super::*;

    #[test]
    fn kimi_needs_a_non_zero_temperature() {
        let kimi = spec("kimi").expect("kimi spec");
        assert_eq!(kimi.temperature(), 1.0);
    }

    #[test]
    fn other_providers_stay_deterministic() {
        for id in ["local", "deepseek", "openai"] {
            if let Some(provider) = spec(id) {
                assert_eq!(provider.temperature(), crate::agent::DEFAULT_TEMPERATURE, "{id}");
            }
        }
    }
}

#[cfg(test)]
mod defaults_tests {
    use super::*;
    use crate::registry::Profile;

    #[test]
    fn profile_values_win_over_provider_values() {
        let profile: Profile = serde_json::from_str(
            r#"{"model":"deepseek-chat","provider":"deepseek","max_tokens":1234,
                "temperature":0.7,"context_limit":9000}"#,
        )
        .expect("profile");
        let defaults = spec("deepseek").expect("spec").defaults_with(Some(&profile));
        assert_eq!(defaults.max_tokens, 1234);
        assert_eq!(defaults.temperature, 0.7);
        assert_eq!(defaults.context_limit, 9000);
    }

    #[test]
    fn provider_values_fill_in_what_the_profile_omits() {
        let deepseek = spec("deepseek").expect("spec");
        let defaults = deepseek.defaults_with(None);
        assert_eq!(defaults.max_tokens, deepseek.max_tokens);
        assert_eq!(defaults.temperature, deepseek.temperature());
        assert_eq!(defaults.context_limit, deepseek.context_limit);
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    #[tokio::test]
    async fn test_connection_rejects_incomplete_configuration() {
        assert!(test_connection("", "model", None, false, 0.0).await.is_err());
        assert!(test_connection("ftp://example.com", "model", None, false, 0.0).await.is_err());
        assert!(test_connection("https://example.com", "", None, false, 0.0).await.is_err());
        let error = test_connection("https://example.com", "model", None, true, 0.0)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("missing API key"));
    }

    #[test]
    fn unknown_provider_profiles_use_the_custom_spec() {
        let profile: crate::registry::Profile = serde_json::from_str(
            r#"{"model":"model","provider":"my-custom","endpoint":"http://localhost:9999/v1"}"#,
        )
        .expect("profile");
        let spec = profile_spec(&profile);
        assert_eq!(spec.id, "custom");
        assert_eq!(spec.key_env, None);
    }
}
