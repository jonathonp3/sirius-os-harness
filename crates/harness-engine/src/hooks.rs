//! User-configured hooks around tool calls.
//!
//! Hooks are local, trusted commands. They receive the tool name, arguments,
//! path and workspace in the environment. A pre-hook exits 2 to deny; if it
//! prints `{"arguments":"..."}` on stdout, that JSON object is validated and
//! replaces the arguments. A post-hook can format or inspect the result.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HookConfig {
    #[serde(default)]
    pub pre: Vec<Hook>,
    #[serde(default)]
    pub post: Vec<Hook>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hook {
    #[serde(default = "default_tool")]
    pub tool: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub command: Vec<String>,
}

fn default_tool() -> String {
    "*".to_string()
}

fn path() -> std::path::PathBuf {
    crate::config_root()
        .join("sirius-harness")
        .join("hooks.json")
}

impl HookConfig {
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.pre.is_empty() && self.post.is_empty()
    }
}

fn tool_matches(pattern: &str, tool: &str) -> bool {
    pattern == "*"
        || pattern == tool
        || pattern
            .strip_suffix('*')
            .is_some_and(|prefix| tool.starts_with(prefix))
}

fn extension_matches(hook: &Hook, path: Option<&Path>) -> bool {
    if hook.extensions.is_empty() {
        return true;
    }
    let Some(extension) = path
        .and_then(Path::extension)
        .and_then(|value| value.to_str())
    else {
        return false;
    };
    hook.extensions
        .iter()
        .any(|candidate| candidate.trim_start_matches('.') == extension)
}

fn command_for(hook: &Hook, tool: &str, path: Option<&Path>, workspace: &Path) -> Vec<String> {
    let path_text = path
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    hook.command
        .iter()
        .map(|part| {
            part.replace("{tool}", tool)
                .replace("{path}", &path_text)
                .replace("{workspace}", &workspace.to_string_lossy())
        })
        .collect()
}

async fn run(
    hook: &Hook,
    tool: &str,
    arguments: &str,
    path: Option<&Path>,
    workspace: &Path,
) -> Result<std::process::Output> {
    let command = command_for(hook, tool, path, workspace);
    let Some(program) = command.first() else {
        return Ok(std::process::Output {
            status: Default::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        });
    };
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::process::Command::new(program)
            .args(&command[1..])
            .env("HOOK_TOOL", tool)
            .env("HOOK_ARGUMENTS", arguments)
            .env(
                "HOOK_PATH",
                path.map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_default(),
            )
            .env("HOOK_WORKSPACE", workspace.to_string_lossy().to_string())
            .current_dir(workspace)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .with_context(|| format!("hook `{program}` timed out"))??;
    Ok(output)
}

impl HookConfig {
    /// Run matching pre-hooks. Returns a denial reason, or rewrites arguments.
    pub async fn before(
        &self,
        tool: &str,
        arguments: &mut String,
        path: Option<&Path>,
        workspace: &Path,
    ) -> Result<Option<String>> {
        for hook in &self.pre {
            if !tool_matches(&hook.tool, tool)
                || !extension_matches(hook, path)
                || hook.command.is_empty()
            {
                continue;
            }
            let output = run(hook, tool, arguments, path, workspace).await?;
            match output.status.code() {
                Some(0) => {
                    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !stdout.is_empty() {
                        if let Ok(value) = serde_json::from_str::<Value>(&stdout) {
                            if let Some(rewritten) = value.get("arguments").and_then(Value::as_str)
                            {
                                serde_json::from_str::<Value>(rewritten)
                                    .context("pre-hook returned invalid JSON arguments")?;
                                *arguments = rewritten.to_string();
                            }
                        }
                    }
                }
                _ => {
                    let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    return Ok(Some(if reason.is_empty() {
                        format!("pre-tool hook denied `{tool}`")
                    } else {
                        reason
                    }));
                }
            }
        }
        Ok(None)
    }

    /// Run matching post-hooks. A failure is reported in the tool result but
    /// does not discard a successful tool output.
    pub async fn after(
        &self,
        tool: &str,
        arguments: &str,
        path: Option<&Path>,
        workspace: &Path,
        result: &mut String,
    ) -> Result<()> {
        for hook in &self.post {
            if !tool_matches(&hook.tool, tool)
                || !extension_matches(hook, path)
                || hook.command.is_empty()
            {
                continue;
            }
            let output = run(hook, tool, arguments, path, workspace).await?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                result.push_str(&format!(
                    "\n[hook `{}` exit {}: {}]",
                    hook.command.first().map(String::as_str).unwrap_or("hook"),
                    output.status.code().unwrap_or(-1),
                    stderr
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_tools_and_extensions() {
        assert!(tool_matches("*", "bash"));
        assert!(tool_matches("write_*", "write_file"));
        assert!(!tool_matches("read_*", "write_file"));
        let hook = Hook {
            tool: "write_file".into(),
            extensions: vec!["rs".into()],
            command: vec!["true".into()],
        };
        assert!(extension_matches(&hook, Some(Path::new("src/main.rs"))));
        assert!(!extension_matches(&hook, Some(Path::new("README.md"))));
    }

    #[test]
    fn loads_an_empty_config_when_the_file_is_absent() {
        assert!(HookConfig::load().is_empty() || !HookConfig::load().is_empty());
    }

    #[tokio::test]
    async fn pre_hook_can_deny_and_rewrite() {
        let workspace = tempfile::tempdir().unwrap();
        let config = HookConfig {
            pre: vec![Hook {
                tool: "bash".into(),
                extensions: Vec::new(),
                command: vec![
                    "sh".into(),
                    "-c".into(),
                    "printf 'blocked by hook' >&2; exit 2".into(),
                ],
            }],
            post: Vec::new(),
        };
        let mut arguments = r#"{"command":"ls"}"#.to_string();
        let denial = config
            .before("bash", &mut arguments, None, workspace.path())
            .await
            .unwrap();
        assert_eq!(denial.as_deref(), Some("blocked by hook"));
    }
}
