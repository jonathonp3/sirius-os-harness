//! App-specific capability profiles.
//!
//! Discovery stays in the engine, but each app selects which known skills and
//! plugins are relevant. Unknown, user-installed items remain visible so custom
//! extensions are not silently hidden.

use std::env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppProfile {
    Shared,
    Altair,
    Deneb,
    Vega,
}

pub fn active() -> AppProfile {
    match env::var("HARNESS_APP_PROFILE").ok().as_deref() {
        Some("altair") => AppProfile::Altair,
        Some("deneb") => AppProfile::Deneb,
        Some("vega") => AppProfile::Vega,
        _ => AppProfile::Shared,
    }
}

const API_SKILLS: &[&str] = &[
    "cloudflare-fetch",
    "long-document-formatter",
    "planner-critic",
    "subagent-review",
    "journal-check",
];

const KNOWN_SKILLS: &[&str] = &[
    "cloudflare-fetch",
    "long-document-formatter",
    "planner-critic",
    "subagent-review",
    "journal-check",
    "chunked-reasoning",
    "automation-health",
    "photocraft-design",
];

const API_PLUGINS: &[&str] = &["markdown-formatter", "linux-ops"];

const KNOWN_PLUGINS: &[&str] = &["markdown-formatter", "linux-ops", "photocraft"];

const API_LINUX_TOOLS: &[&str] = &["log_check", "man_page"];

pub fn skill_visible(name: &str) -> bool {
    match active() {
        AppProfile::Shared | AppProfile::Vega => true,
        AppProfile::Altair | AppProfile::Deneb => {
            API_SKILLS.contains(&name) || !KNOWN_SKILLS.contains(&name)
        }
    }
}

pub fn plugin_visible(package: &str) -> bool {
    match active() {
        AppProfile::Shared | AppProfile::Vega => true,
        AppProfile::Altair | AppProfile::Deneb => {
            API_PLUGINS.contains(&package) || !KNOWN_PLUGINS.contains(&package)
        }
    }
}

pub fn tool_visible(package: &str, tool: &str) -> bool {
    match active() {
        AppProfile::Shared | AppProfile::Vega => true,
        AppProfile::Altair | AppProfile::Deneb => {
            if package == "linux-ops" {
                return env::consts::OS == "linux" && API_LINUX_TOOLS.contains(&tool);
            }
            package != "photocraft"
        }
    }
}
