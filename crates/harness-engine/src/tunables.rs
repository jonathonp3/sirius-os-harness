//! Per-app tunable overrides.
//!
//! The built-in defaults stay in `agent.rs`; this file only holds values the
//! user has chosen in an app's Settings. Omitted fields fall back to the app's
//! normal default, so clearing a field is the same as resetting it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config_home;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppTunables {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_children: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
}

impl AppTunables {
    pub fn is_empty(&self) -> bool {
        self.max_tokens.is_none()
            && self.max_steps.is_none()
            && self.temperature.is_none()
            && self.max_children.is_none()
            && self.max_depth.is_none()
    }
}

pub fn path() -> PathBuf {
    config_home().join("sirius-harness").join("tunables.json")
}

fn read_all() -> BTreeMap<String, AppTunables> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Load one app's overrides. Missing/corrupt files simply mean no overrides.
pub fn load(app: &str) -> AppTunables {
    read_all().remove(app).unwrap_or_default()
}

/// Save one app's overrides. An empty value removes the app entry entirely.
pub fn save(app: &str, value: &AppTunables) -> anyhow::Result<()> {
    let mut all = read_all();
    if value.is_empty() {
        all.remove(app);
    } else {
        all.insert(app.to_string(), value.clone());
    }
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&all)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text + "\n")?;
    std::fs::rename(tmp, path)?;
    Ok(())
}
