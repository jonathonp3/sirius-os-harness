//! Shared engine primitives for Sirius OS harness applications.

pub mod approval;
pub mod capabilities;
pub mod feedback;
pub mod calc;
pub mod llm;
pub mod providers;
pub mod registry;
pub mod provider_manager;
pub mod session;
pub mod snapshot;
pub mod tunables;
pub mod governor;
pub mod hooks;
pub mod mcp;
pub mod memory;
pub mod plugins;
pub mod web;
pub mod tools;
pub mod agent;
pub mod journal;
pub mod orchestrator;
pub mod bundles;
pub mod automations;
pub mod workspaces;
pub mod paths;
pub mod permissions;
pub mod worker_pool;

/// XDG config root.
pub fn config_home() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| std::path::PathBuf::from(".config"))
}
pub use paths::{config_root, data_root};
pub mod workflow;
