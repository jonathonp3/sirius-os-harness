//! Named model profiles: endpoint, model, context limit, output budget, sampling.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::tools::ToolProfile;

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub model: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub context_limit: Option<usize>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub think: Option<bool>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub max_depth: Option<usize>,
    #[serde(default)]
    pub max_children: Option<usize>,
    /// Tool surface for this profile. Missing means lean (the default).
    #[serde(default)]
    pub tool_profile: Option<ToolProfile>,
    #[serde(default)]
    pub tool_policy: Option<String>,
    #[serde(default)]
    pub allow_tools: Option<Vec<String>>,
    #[serde(default)]
    pub deny_tools: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub models: HashMap<String, Profile>,
}

/// App-facing profile names that have been renamed, oldest name first.
pub const PROFILE_RENAMES: &[(&str, &str)] = &[("deepseek-v4.1-flash", "deepseek-flash-latest")];

/// Rename legacy profiles while preserving the profile data and selected default.
pub fn migrate_profile_names(registry: &mut Registry) -> bool {
    let mut changed = false;
    for (old, new) in PROFILE_RENAMES {
        if let Some(profile) = registry.models.remove(*old) {
            registry
                .models
                .entry((*new).to_string())
                .or_insert(profile);
            changed = true;
        }
        if registry.default.as_deref() == Some(*old) {
            registry.default = Some((*new).to_string());
            changed = true;
        }
    }
    changed
}

/// JSON equivalent for registries whose unknown fields must be preserved.
pub fn migrate_json_profile_names(registry: &mut serde_json::Value) -> bool {
    let mut changed = false;
    if let Some(models) = registry
        .get_mut("models")
        .and_then(serde_json::Value::as_object_mut)
    {
        for (old, new) in PROFILE_RENAMES {
            if let Some(profile) = models.remove(*old) {
                models.entry((*new).to_string()).or_insert(profile);
                changed = true;
            }
        }
    }
    if let Some(default) = registry
        .get("default")
        .and_then(serde_json::Value::as_str)
        .map(ToString::to_string)
    {
        if let Some((_, new)) = PROFILE_RENAMES.iter().find(|(old, _)| *old == default) {
            registry["default"] = serde_json::Value::String((*new).to_string());
            changed = true;
        }
    }
    changed
}

pub fn default_path() -> Result<PathBuf> {
    Ok(crate::config_root().join("models.json"))
}

/// Find the nearest `.harness/<file>` walking up from the workspace.
pub fn discover_named(start: &Path, file: &str) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(directory) = current {
        let candidate = directory.join(".harness").join(file);
        if candidate.exists() {
            return Some(candidate);
        }
        current = directory.parent();
    }
    None
}

pub fn discover(start: &Path) -> Option<PathBuf> {
    discover_named(start, "models.json")
}

pub fn load(path: &Path) -> Result<Option<Registry>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading registry {}", path.display()))?;
    let registry: Registry =
        serde_json::from_str(&text).with_context(|| format!("parsing registry {}", path.display()))?;
    Ok(Some(registry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_renamed_profiles_and_default() {
        let mut registry: Registry = serde_json::from_str(
            r#"{
                "default": "deepseek-v4.1-flash",
                "models": {
                    "deepseek-v4.1-flash": {
                        "provider": "deepseek",
                        "model": "deepseek-flash",
                        "endpoint": "https://api.deepseek.com"
                    }
                }
            }"#,
        )
        .unwrap();

        assert!(migrate_profile_names(&mut registry));
        assert!(!registry.models.contains_key("deepseek-v4.1-flash"));
        assert_eq!(registry.models["deepseek-flash-latest"].model, "deepseek-flash");
        assert_eq!(registry.default.as_deref(), Some("deepseek-flash-latest"));
    }

    #[test]
    fn migrates_json_profiles_and_default() {
        let mut registry: serde_json::Value = serde_json::from_str(
            r#"{
                "default": "deepseek-v4.1-flash",
                "models": {
                    "deepseek-v4.1-flash": {
                        "provider": "deepseek",
                        "model": "deepseek-flash"
                    }
                }
            }"#,
        )
        .unwrap();

        assert!(migrate_json_profile_names(&mut registry));
        assert_eq!(registry["default"], "deepseek-flash-latest");
        assert_eq!(
            registry["models"]["deepseek-flash-latest"]["model"],
            "deepseek-flash"
        );
        assert!(registry["models"].get("deepseek-v4.1-flash").is_none());
    }
}
