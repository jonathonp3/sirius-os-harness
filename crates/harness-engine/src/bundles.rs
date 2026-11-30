//! Trusted profile-installed client bundles for the Local Harness UI.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct BundleManifest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub styles: Vec<String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub description: String,
}

fn default_entry() -> String {
    "client.js".to_string()
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: BundleManifest,
}

pub fn profile_root() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/local-harness/bundles")
}

pub fn load() -> Vec<Bundle> {
    let root = profile_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut bundles = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let id = match dir.file_name().and_then(|name| name.to_str()) {
            Some(id) if valid_id(id) => id.to_string(),
            _ => continue,
        };
        let path = dir.join("bundle.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<BundleManifest>(&text) else {
            continue;
        };
        if !manifest.enabled || !valid_relative(&manifest.entry) {
            continue;
        }
        if manifest.styles.iter().any(|style| !valid_relative(style)) {
            continue;
        }
        bundles.push(Bundle { id, dir, manifest });
    }
    bundles.sort_by(|a, b| a.id.cmp(&b.id));
    bundles
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_')
}

fn valid_relative(path: &str) -> bool {
    let path = Path::new(path);
    !path.is_absolute()
        && path.components().all(|component| {
            matches!(component, std::path::Component::Normal(_))
        })
}

pub fn asset(bundle: &Bundle, file: &str) -> Result<PathBuf> {
    if !valid_relative(file) {
        bail!("invalid bundle asset path");
    }
    let root = bundle.dir.canonicalize().context("resolving bundle directory")?;
    let candidate = bundle.dir.join(file).canonicalize().context("resolving bundle asset")?;
    if !candidate.starts_with(&root) {
        bail!("bundle asset escapes its directory");
    }
    if !candidate.is_file() {
        bail!("bundle asset is not a file");
    }
    Ok(candidate)
}
