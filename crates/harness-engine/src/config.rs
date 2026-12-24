//! Shared construction of the engine configuration used by every frontend.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{bail, Result};

use crate::agent::{AgentMode, Config, SessionTunables, DEFAULT_MAX_TOKENS};
use crate::approval::Approver;
use crate::governor::ModelInfo;
use crate::mcp::McpServer;
use crate::plugins::Plugin;
use crate::providers::{self, Spec};
use crate::registry::Profile;
use crate::tools::{ToolPolicy, ToolProfile, ToolScopes};

/// Provider endpoint, credentials, and provider-derived defaults.
#[derive(Debug, Clone)]
pub struct ProviderSettings {
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
    pub remote: bool,
    pub context_limit: usize,
    pub max_tokens: u32,
    pub temperature: f32,
}

impl ProviderSettings {
    /// Resolve a named registry profile through the provider table.
    pub fn from_profile(profile: &Profile, fallback: Spec) -> Result<Self> {
        Self::from_profile_with_env(profile, fallback, None)
    }

    /// Resolve a named profile with an optional CLI/environment key override.
    pub fn from_profile_with_env(
        profile: &Profile,
        fallback: Spec,
        api_key_env: Option<&str>,
    ) -> Result<Self> {
        let spec = providers::profile_spec_with(profile, fallback);
        let endpoint = profile
            .endpoint
            .clone()
            .unwrap_or_else(|| spec.endpoint.to_string());
        if endpoint.is_empty() {
            bail!("profile has no endpoint");
        }
        let api_key =
            providers::api_key_with(&spec, api_key_env.or(profile.api_key_env.as_deref()))
                .ok()
                .flatten();
        if spec.key_env.is_some() && api_key.is_none() {
            bail!(
                "missing {} — add it to ~/.config/sirius-harness/secrets.env (mode 600)",
                api_key_env
                    .or(profile.api_key_env.as_deref())
                    .or(spec.key_env)
                    .unwrap_or("API key")
            );
        }
        let defaults = spec.defaults_with(Some(profile));
        Ok(Self {
            endpoint,
            model: profile.model.clone(),
            api_key,
            remote: spec.id != "local",
            context_limit: defaults.context_limit,
            max_tokens: defaults.max_tokens,
            temperature: defaults.temperature,
        })
    }

    /// Build provider settings from values the frontend has already resolved.
    pub fn new(
        endpoint: impl Into<String>,
        model: impl Into<String>,
        api_key: Option<String>,
        remote: bool,
        context_limit: usize,
        max_tokens: u32,
        temperature: f32,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            model: model.into(),
            api_key,
            remote,
            context_limit,
            max_tokens,
            temperature,
        }
    }
}

/// Inputs for the CLI-style profile-or-active-provider selection.
pub struct ProviderQuery {
    pub profile: Option<Profile>,
    pub profile_name: Option<String>,
    pub use_active_provider: bool,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub context_limit: Option<usize>,
    pub temperature: Option<f32>,
    pub api_key_env: Option<String>,
}

/// Fully resolved provider settings plus the metadata the CLI reports.
pub struct ProviderResolution {
    pub settings: ProviderSettings,
    pub provider_label: String,
    pub provider_max_tokens: Option<u32>,
}

impl ProviderSettings {
    /// Resolve a profile, or the active local/remote provider when no explicit
    /// profile was selected. Explicit CLI overrides win over both.
    pub fn resolve(query: ProviderQuery) -> Result<ProviderResolution> {
        let active_spec = if query.use_active_provider {
            let selected = providers::active()?;
            providers::spec(&selected).filter(|provider| provider.id != "local")
        } else {
            None
        };
        Self::resolve_with_active(query, active_spec)
    }

    fn resolve_with_active(
        query: ProviderQuery,
        active_spec: Option<Spec>,
    ) -> Result<ProviderResolution> {
        let fallback = providers::spec("custom").expect("custom provider");
        let profile_temperature = query
            .profile
            .as_ref()
            .and_then(|profile| profile.temperature);
        let (mut settings, provider_label, provider_max_tokens) = if let Some(spec) = active_spec {
            let api_key = providers::api_key_with(&spec, query.api_key_env.as_deref())?;
            (
                Self::new(
                    spec.endpoint,
                    spec.model,
                    api_key,
                    true,
                    spec.context_limit,
                    spec.max_tokens,
                    spec.temperature(),
                ),
                spec.label.to_string(),
                Some(spec.max_tokens),
            )
        } else if let Some(profile) = &query.profile {
            let settings =
                Self::from_profile_with_env(profile, fallback, query.api_key_env.as_deref())?;
            let spec = providers::profile_spec_with(profile, fallback);
            let max_tokens = (spec.max_tokens > 0).then_some(spec.max_tokens);
            (
                settings,
                query
                    .profile_name
                    .clone()
                    .unwrap_or_else(|| "none".to_string()),
                max_tokens,
            )
        } else {
            let api_key = providers::api_key_with(&providers::LOCAL, query.api_key_env.as_deref())
                .ok()
                .flatten();
            (
                Self::new(
                    "http://127.0.0.1:8080",
                    "Qwen3.5-9B-Q4_K_M",
                    api_key,
                    false,
                    32_768,
                    DEFAULT_MAX_TOKENS,
                    providers::LOCAL.temperature(),
                ),
                query
                    .profile_name
                    .clone()
                    .unwrap_or_else(|| "none".to_string()),
                None,
            )
        };
        if let Some(endpoint) = query.endpoint {
            settings.endpoint = endpoint;
        }
        if let Some(model) = query.model {
            settings.model = model;
        }
        if let Some(context_limit) = query.context_limit {
            settings.context_limit = context_limit;
        }
        if let Some(temperature) = query.temperature.or(profile_temperature) {
            settings.temperature = temperature;
        }
        Ok(ProviderResolution {
            settings,
            provider_label,
            provider_max_tokens,
        })
    }
}

/// Assemble an [`agent::Config`][Config] with one set of defaults and overrides.
pub struct ConfigBuilder {
    provider: ProviderSettings,
    workspace: PathBuf,
    data_dir: PathBuf,
    tunables: SessionTunables,
    policy: ToolPolicy,
    plugins: Arc<Vec<Plugin>>,
    mcp: Arc<Vec<Arc<McpServer>>>,
    scopes: ToolScopes,
    tool_profile: ToolProfile,
    approver: Arc<dyn Approver>,
    dry_run: bool,
    think: bool,
    reasoning_effort: Option<String>,
    disabled_skills: Vec<String>,
    disabled_plugins: Vec<String>,
    model_info: Option<ModelInfo>,
    cancel: Option<Arc<AtomicBool>>,
    depth: usize,
    mode: AgentMode,
    web: bool,
    documents: bool,
    allow_downloads: bool,
    hide_tool_result_get: bool,
    automation_mode: bool,
}

impl ConfigBuilder {
    pub fn new(
        provider: ProviderSettings,
        workspace: PathBuf,
        data_dir: PathBuf,
        approver: Arc<dyn Approver>,
    ) -> Self {
        let tunables = SessionTunables {
            max_tokens: provider.max_tokens,
            temperature: provider.temperature,
            ..SessionTunables::chat()
        };
        Self {
            provider,
            workspace,
            data_dir,
            tunables,
            policy: ToolPolicy::ReadOnly,
            plugins: Arc::new(Vec::new()),
            mcp: Arc::new(Vec::new()),
            scopes: ToolScopes::default(),
            tool_profile: ToolProfile::Lean,
            approver,
            dry_run: false,
            think: false,
            reasoning_effort: None,
            disabled_skills: Vec::new(),
            disabled_plugins: Vec::new(),
            model_info: None,
            cancel: None,
            depth: 0,
            mode: AgentMode::Chat,
            web: false,
            documents: false,
            allow_downloads: false,
            hide_tool_result_get: true,
            automation_mode: false,
        }
    }

    pub fn with_tunables(mut self, tunables: SessionTunables) -> Self {
        self.tunables = tunables;
        self
    }

    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.tunables.max_steps = max_steps;
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.tunables.max_tokens = max_tokens;
        self
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.tunables.temperature = temperature;
        self
    }

    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.tunables.max_depth = max_depth;
        self
    }

    pub fn with_max_children(mut self, max_children: usize) -> Self {
        self.tunables.max_children = max_children;
        self
    }

    pub fn with_policy(mut self, policy: ToolPolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn with_plugins(mut self, plugins: Arc<Vec<Plugin>>) -> Self {
        self.plugins = plugins;
        self
    }

    pub fn with_mcp(mut self, mcp: Arc<Vec<Arc<McpServer>>>) -> Self {
        self.mcp = mcp;
        self
    }

    pub fn with_scopes(mut self, scopes: ToolScopes) -> Self {
        self.scopes = scopes;
        self
    }

    pub fn with_tool_profile(mut self, tool_profile: ToolProfile) -> Self {
        self.tool_profile = tool_profile;
        self
    }

    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    pub fn with_think(mut self, think: bool) -> Self {
        self.think = think;
        self
    }

    pub fn with_reasoning_effort(mut self, reasoning_effort: Option<String>) -> Self {
        self.reasoning_effort = reasoning_effort;
        self
    }

    pub fn with_disabled_skills(mut self, disabled_skills: Vec<String>) -> Self {
        self.disabled_skills = disabled_skills;
        self
    }

    pub fn with_disabled_plugins(mut self, disabled_plugins: Vec<String>) -> Self {
        self.disabled_plugins = disabled_plugins;
        self
    }

    pub fn with_model_info(mut self, model_info: ModelInfo) -> Self {
        self.model_info = Some(model_info);
        self
    }

    pub fn with_cancel(mut self, cancel: Option<Arc<AtomicBool>>) -> Self {
        self.cancel = cancel;
        self
    }

    pub fn with_mode(mut self, mode: AgentMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_web(mut self, web: bool) -> Self {
        self.web = web;
        self
    }

    pub fn with_documents(mut self, documents: bool) -> Self {
        self.documents = documents;
        self
    }

    pub fn with_allow_downloads(mut self, allow_downloads: bool) -> Self {
        self.allow_downloads = allow_downloads;
        self
    }

    pub fn with_hide_tool_result_get(mut self, hide_tool_result_get: bool) -> Self {
        self.hide_tool_result_get = hide_tool_result_get;
        self
    }

    pub fn with_automation_mode(mut self, automation_mode: bool) -> Self {
        self.automation_mode = automation_mode;
        self
    }

    pub fn build(self) -> Config {
        let model_info = self.model_info.unwrap_or_else(|| ModelInfo {
            model: self.provider.model.clone(),
            n_ctx: self.provider.context_limit,
            slots: 1,
        });
        let governor = self
            .tunables
            .governor(model_info, self.provider.context_limit);
        Config {
            endpoint: self.provider.endpoint,
            model: self.provider.model,
            api_key: self.provider.api_key,
            remote: self.provider.remote,
            workspace: self.workspace,
            data_dir: self.data_dir,
            max_steps: self.tunables.max_steps,
            max_tokens: self.tunables.max_tokens,
            temperature: self.tunables.temperature,
            policy: self.policy,
            plugins: self.plugins,
            mcp: self.mcp,
            scopes: self.scopes,
            tool_profile: self.tool_profile,
            approver: self.approver,
            dry_run: self.dry_run,
            think: self.think,
            reasoning_effort: self.reasoning_effort,
            disabled_skills: self.disabled_skills,
            disabled_plugins: self.disabled_plugins,
            governor,
            cancel: self.cancel,
            depth: self.depth,
            max_depth: self.tunables.max_depth,
            max_children: self.tunables.max_children,
            mode: self.mode,
            web: self.web,
            documents: self.documents,
            allow_downloads: self.allow_downloads,
            hide_tool_result_get: self.hide_tool_result_get,
            automation_mode: self.automation_mode,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval;

    #[test]
    fn provider_settings_resolve_profile_defaults() {
        let profile: Profile = serde_json::from_value(serde_json::json!({
            "model": "test-model",
            "endpoint": "https://example.test/v1",
            "provider": "custom",
            "max_tokens": 1000,
            "temperature": 0.25
        }))
        .unwrap();
        let fallback = providers::spec("custom").expect("custom provider");
        let provider = ProviderSettings::from_profile(&profile, fallback).unwrap();
        assert_eq!(provider.endpoint, "https://example.test/v1");
        assert_eq!(provider.model, "test-model");
        assert_eq!(provider.api_key, None);
        assert!(provider.remote);
        assert_eq!(provider.max_tokens, 1000);
        assert_eq!(provider.temperature, 0.25);
    }

    #[test]
    fn config_builder_applies_overrides() {
        let provider = ProviderSettings::new(
            "https://example.test/v1",
            "test-model",
            None,
            true,
            8192,
            1000,
            0.25,
        );
        let builder = ConfigBuilder::new(
            provider,
            PathBuf::from("/tmp/workspace"),
            PathBuf::from("/tmp/data"),
            approval::deny(),
        )
        .with_max_steps(128)
        .with_max_depth(2)
        .with_max_children(4)
        .with_mode(AgentMode::Orchestrator)
        .with_policy(ToolPolicy::Full)
        .with_think(true)
        .with_web(true)
        .with_hide_tool_result_get(false);
        let config = builder.build();
        assert_eq!(config.max_steps, 128);
        assert_eq!(config.max_depth, 2);
        assert_eq!(config.max_children, 4);
        assert_eq!(config.mode, AgentMode::Orchestrator);
        assert_eq!(config.policy, ToolPolicy::Full);
        assert_eq!(config.max_tokens, 1000);
        assert_eq!(config.temperature, 0.25);
        assert!(config.think);
        assert!(config.web);
        assert!(!config.hide_tool_result_get);
        assert_eq!(config.governor.model, "test-model");
        assert_eq!(config.governor.context_limit, 8192);
        assert_eq!(config.governor.max_tokens, 1000);
    }

    #[test]
    fn resolver_prefers_active_provider_over_profile_connection() {
        let profile: Profile = serde_json::from_value(serde_json::json!({
            "model": "profile-model",
            "endpoint": "https://profile.test/v1",
            "provider": "custom",
            "max_tokens": 500,
            "temperature": 0.2
        }))
        .unwrap();
        let query = ProviderQuery {
            profile: Some(profile),
            profile_name: Some("profile".to_string()),
            use_active_provider: true,
            endpoint: None,
            model: None,
            context_limit: None,
            temperature: None,
            api_key_env: None,
        };
        let active = Spec {
            id: "test-provider",
            label: "Test Provider",
            endpoint: "https://active.test/v1",
            model: "active-model",
            context_limit: 8192,
            max_tokens: 2048,
            key_env: None,
        };
        let resolved = ProviderSettings::resolve_with_active(query, Some(active)).unwrap();
        assert_eq!(resolved.settings.endpoint, "https://active.test/v1");
        assert_eq!(resolved.settings.model, "active-model");
        assert_eq!(resolved.settings.context_limit, 8192);
        assert_eq!(resolved.settings.max_tokens, 2048);
        assert!(resolved.settings.remote);
        assert_eq!(resolved.settings.temperature, 0.2);
        assert_eq!(resolved.provider_label, "Test Provider");
        assert_eq!(resolved.provider_max_tokens, Some(2048));
    }

    #[test]
    fn resolver_uses_profile_without_active_provider() {
        let profile: Profile = serde_json::from_value(serde_json::json!({
            "model": "profile-model",
            "endpoint": "https://profile.test/v1",
            "provider": "custom",
            "temperature": 0.2
        }))
        .unwrap();
        let query = ProviderQuery {
            profile: Some(profile),
            profile_name: Some("profile".to_string()),
            use_active_provider: false,
            endpoint: None,
            model: None,
            context_limit: None,
            temperature: None,
            api_key_env: None,
        };
        let resolved = ProviderSettings::resolve_with_active(query, None).unwrap();
        assert_eq!(resolved.settings.endpoint, "https://profile.test/v1");
        assert_eq!(resolved.settings.model, "profile-model");
        assert_eq!(resolved.settings.temperature, 0.2);
        assert_eq!(resolved.provider_label, "profile");
        assert_eq!(resolved.provider_max_tokens, Some(4096));
    }
}
