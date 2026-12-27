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
    config_root().join("sirius-harness").join("permission-profile")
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
    let profile = get(name).ok_or_else(|| anyhow::anyhow!("unknown permission profile `{name}`"))?;
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{}\n", profile.name))?;
    Ok(profile)
}

/// Whether apps should ask the user to approve tool calls.
///
/// This is a shared setting for Vega, Altair, Deneb, and Lyra. It defaults to
/// disabled: tool calls run without approval unless the user explicitly turns
/// permission prompts back on in Settings. The selected permission profile and
/// its sandbox rules still apply either way.
pub fn prompt_permissions_path() -> std::path::PathBuf {
    config_root().join("prompt-permissions")
}

fn prompt_permissions_enabled_at(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .map(|text| text.trim().eq_ignore_ascii_case("enabled"))
        .unwrap_or(false)
}

pub fn prompt_permissions_enabled() -> bool {
    prompt_permissions_enabled_at(&prompt_permissions_path())
}

fn write_prompt_permissions_at(path: &std::path::Path, enabled: bool) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, if enabled { "enabled\n" } else { "disabled\n" })?;
    Ok(())
}

pub fn set_prompt_permissions_enabled(enabled: bool) -> anyhow::Result<()> {
    write_prompt_permissions_at(&prompt_permissions_path(), enabled)
}

/// User-granted Git repositories, one canonical worktree root per line.
///
/// These repositories may run `git add`, `git commit` and `git push`. Every
/// other repository is blocked from those write operations until the user adds
/// it here; the list is deliberately separate from the named permission
/// profile so granting a repository survives app updates and restarts.
pub fn git_repositories_path() -> std::path::PathBuf {
    config_root().join("git-repositories")
}

fn git_repository_root(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8(output.stdout).ok()?;
    let root = std::path::Path::new(root.trim());
    std::fs::canonicalize(root).ok()
}

/// Read the allowed repository list. Missing or malformed entries are skipped
/// so an interrupted edit cannot make every Git command disagree about the
/// path.
pub fn git_repositories() -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(git_repositories_path()) else {
        return Vec::new();
    };
    let mut repositories: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(ToString::to_string)
        .collect();
    repositories.sort();
    repositories.dedup();
    repositories
}

fn write_git_repositories(repositories: &[String]) -> anyhow::Result<()> {
    let path = git_repositories_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut entries = repositories.to_vec();
    entries.sort();
    entries.dedup();
    let mut body = entries.join("\n");
    if !body.is_empty() {
        body.push('\n');
    }
    std::fs::write(path, body)?;
    Ok(())
}

/// Add a folder's Git worktree root to the persistent allowlist.
pub fn add_git_repository(path: &std::path::Path) -> anyhow::Result<String> {
    let root = git_repository_root(path)
        .ok_or_else(|| anyhow::anyhow!("{} is not inside a Git repository", path.display()))?;
    let root = root.to_string_lossy().to_string();
    let mut repositories = git_repositories();
    if !repositories.iter().any(|item| item == &root) {
        repositories.push(root.clone());
        write_git_repositories(&repositories)?;
    }
    Ok(root)
}

/// Remove a repository from the persistent allowlist. Accepting a subdirectory
/// resolves to the same stored worktree root.
pub fn remove_git_repository(path: &std::path::Path) -> anyhow::Result<()> {
    let resolved = git_repository_root(path)
        .or_else(|| std::fs::canonicalize(path).ok())
        .unwrap_or_else(|| path.to_path_buf())
        .to_string_lossy()
        .to_string();
    let mut repositories = git_repositories();
    repositories.retain(|item| item != &resolved);
    write_git_repositories(&repositories)
}

/// Whether the supplied path belongs to a worktree the user explicitly allowed
/// to run Git write operations in.
pub fn git_repository_allowed(path: &std::path::Path) -> bool {
    let Some(root) = git_repository_root(path) else {
        return false;
    };
    let root = root.to_string_lossy();
    git_repositories().iter().any(|item| item == root.as_ref())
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
        client.complete(&messages, &[], 32, 0.0, false, None, None, None, &mut ignore),
    )
    .await
    {
        Ok(Ok(turn)) => {
            let text = turn.content.trim();
            if text.to_ascii_uppercase().starts_with("ALLOW") {
                GuardianDecision::Allow
            } else if let Some(reason) = text.strip_prefix("DENY:").or_else(|| text.strip_prefix("DENY")) {
                GuardianDecision::Deny(reason.trim().to_string())
            } else {
                GuardianDecision::Fallback
            }
        }
        _ => GuardianDecision::Fallback,
    }
}

#[cfg(test)]
mod prompt_permissions_tests {
    use super::{prompt_permissions_enabled_at, write_prompt_permissions_at};

    #[test]
    fn prompt_permissions_default_off_and_round_trip() {
        let root = std::env::temp_dir().join(format!(
            "sirius-prompt-permissions-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("prompt-permissions");

        assert!(!prompt_permissions_enabled_at(&path));

        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&path, "unknown\n").unwrap();
        assert!(!prompt_permissions_enabled_at(&path));

        write_prompt_permissions_at(&path, true).unwrap();
        assert!(prompt_permissions_enabled_at(&path));

        write_prompt_permissions_at(&path, false).unwrap();
        assert!(!prompt_permissions_enabled_at(&path));

        let _ = std::fs::remove_dir_all(&root);
    }
}
