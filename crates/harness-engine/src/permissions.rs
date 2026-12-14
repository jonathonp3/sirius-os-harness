//! Named permission profiles: sandbox, approval and reviewer are separate.

use serde::{Deserialize, Serialize};

use crate::config_root;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxMode {
    ReadOnly,
    WorkspaceWrite,
    DangerFullAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalMode {
    OnRequest,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reviewer {
    User,
    Guardian,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionProfile {
    pub name: String,
    pub sandbox: SandboxMode,
    pub approval: ApprovalMode,
    pub reviewer: Reviewer,
    #[serde(default)]
    pub network_access: bool,
    #[serde(default)]
    pub writable_roots: Vec<String>,
}

pub fn path() -> std::path::PathBuf {
    config_root()
        .join("sirius-harness")
        .join("permission-profile")
}

pub fn builtins() -> Vec<PermissionProfile> {
    vec![
        PermissionProfile {
            name: "read-only".into(),
            sandbox: SandboxMode::ReadOnly,
            approval: ApprovalMode::OnRequest,
            reviewer: Reviewer::User,
            network_access: false,
            writable_roots: Vec::new(),
        },
        PermissionProfile {
            name: "auto".into(),
            sandbox: SandboxMode::WorkspaceWrite,
            approval: ApprovalMode::OnRequest,
            reviewer: Reviewer::Guardian,
            network_access: false,
            writable_roots: Vec::new(),
        },
        PermissionProfile {
            name: "workspace-write".into(),
            sandbox: SandboxMode::WorkspaceWrite,
            approval: ApprovalMode::OnRequest,
            reviewer: Reviewer::User,
            network_access: false,
            writable_roots: Vec::new(),
        },
        PermissionProfile {
            name: "full-access".into(),
            sandbox: SandboxMode::DangerFullAccess,
            approval: ApprovalMode::Never,
            reviewer: Reviewer::User,
            network_access: true,
            writable_roots: Vec::new(),
        },
    ]
}

pub fn get(name: &str) -> Option<PermissionProfile> {
    builtins().into_iter().find(|profile| profile.name == name)
}

pub fn active() -> PermissionProfile {
    let name = std::env::var("HARNESS_PERMISSION_PROFILE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| std::fs::read_to_string(path()).ok())
        .unwrap_or_else(|| "full-access".to_string());
    get(name.trim()).unwrap_or_else(|| get("full-access").expect("full-access profile"))
}

pub fn set(name: &str) -> anyhow::Result<PermissionProfile> {
    let profile =
        get(name).ok_or_else(|| anyhow::anyhow!("unknown permission profile `{name}`"))?;
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{}\n", profile.name))?;
    Ok(profile)
}

#[derive(Debug, Clone)]
pub enum GuardianDecision {
    Allow,
    Deny(String),
    Fallback,
}

/// Ask the local model to review a dangerous action. This runs sequentially
/// before the action, so it never consumes an extra model slot in parallel.
pub async fn guardian_review(
    client: &crate::llm::Client,
    request: &crate::approval::ApprovalRequest,
) -> GuardianDecision {
    let system = "You are a security reviewer for a local coding agent. Approve only a concrete, necessary action that stays inside the stated workspace and does not damage unrelated data. Reply exactly ALLOW or DENY: <short reason>.";
    let user = format!(
        "Tool: {}\nReason: {}\nArguments (truncated):\n{}",
        request.name,
        request.reason,
        request.arguments.chars().take(2_000).collect::<String>()
    );
    let messages = vec![
        crate::llm::Message::system(system),
        crate::llm::Message::user(user),
    ];
    let mut ignore = |_reasoning: bool, _text: &str| {};
    match tokio::time::timeout(
        std::time::Duration::from_secs(20),
        client.complete(
            &messages,
            &[],
            32,
            0.0,
            false,
            None,
            None,
            None,
            &mut ignore,
        ),
    )
    .await
    {
        Ok(Ok(turn)) => {
            let text = turn.content.trim();
            if text.to_ascii_uppercase().starts_with("ALLOW") {
                GuardianDecision::Allow
            } else if let Some(reason) = text
                .strip_prefix("DENY:")
                .or_else(|| text.strip_prefix("DENY"))
            {
                GuardianDecision::Deny(reason.trim().to_string())
            } else {
                GuardianDecision::Fallback
            }
        }
        _ => GuardianDecision::Fallback,
    }
}
