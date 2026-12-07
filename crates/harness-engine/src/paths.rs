use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const CONFIG_NAMESPACE: &str = "sirius-harness";
pub const LEGACY_CONFIG_NAMESPACE: &str = "local-harness";

pub fn config_root() -> PathBuf {
    crate::config_home().join(CONFIG_NAMESPACE)
}

pub fn legacy_config_root() -> PathBuf {
    crate::config_home().join(LEGACY_CONFIG_NAMESPACE)
}

pub fn data_root() -> PathBuf {
    if let Some(namespace) = std::env::var_os("HARNESS_DATA_NAMESPACE") {
        return data_home().join(namespace);
    }
    data_home().join(CONFIG_NAMESPACE)
}

pub fn legacy_data_root() -> PathBuf {
    data_home().join(LEGACY_CONFIG_NAMESPACE)
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(|| PathBuf::from(".local/share"))
}

/// Copy the old namespace to the new one once. The old tree is left in place
/// so a failed upgrade can be rolled back.
pub fn migrate_legacy_state() -> Result<()> {
    migrate_tree(&legacy_config_root(), &config_root())?;
    migrate_tree(&legacy_data_root(), &data_root())?;
    Ok(())
}

fn migrate_tree(old: &Path, new: &Path) -> Result<()> {
    if new.exists() || !old.is_dir() {
        return Ok(());
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    copy_tree(old, new)
        .with_context(|| format!("migrating {} to {}", old.display(), new.display()))?;
    Ok(())
}

fn copy_tree(source: &Path, target: &Path) -> Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        let metadata = std::fs::symlink_metadata(&source_path)?;
        if metadata.is_dir() {
            copy_tree(&source_path, &target_path)?;
        } else if metadata.is_file() {
            std::fs::copy(&source_path, &target_path)?;
            std::fs::set_permissions(&target_path, metadata.permissions())?;
        }
    }
    Ok(())
}
