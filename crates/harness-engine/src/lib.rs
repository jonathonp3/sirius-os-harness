//! Shared engine primitives for Sirius OS harness applications.

pub mod agent;
pub mod approval;
pub mod automations;
pub mod bundles;
pub mod calc;
pub mod capabilities;
pub mod compare;
pub mod config;
pub mod direct;
pub mod documents;
pub mod feedback;
pub mod governor;
pub mod hooks;
pub mod journal;
pub mod llm;
pub mod mcp;
pub mod memory;
pub mod orchestrator;
pub mod paths;
pub mod permissions;
pub mod plugins;
pub mod presets;
pub mod provider_manager;
pub mod providers;
pub mod registry;
pub mod session;
pub mod snapshot;
pub mod staged;
pub mod sync;
pub mod tools;
pub mod tunables;
pub mod web;
pub mod worker_pool;
pub mod workspaces;

/// XDG config root.
pub fn config_home() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from(".config"))
}
pub use paths::{config_root, data_root};
pub mod workflow;

#[cfg(test)]
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
