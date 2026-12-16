//! Optional in-process replacements for selected MCP servers.
//!
//! This is a spike behind `HARNESS_DIRECT_TOOLS`. The model still emits the
//! same tool-call names and schemas; only the transport changes from an MCP
//! subprocess to a direct Rust call. The existing MCP path stays the default.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::Utc;
use serde_json::{json, Value};
use tokio::process::Command;

use crate::mcp::McpTool;

const ENV_VAR: &str = "HARNESS_DIRECT_TOOLS";
const WEB: &str = "web";
const ORCHESTRATOR: &str = "orchestrator";

/// Whether a configured MCP server should be replaced by the direct provider.
pub fn enabled(server: &str) -> bool {
    enabled_from(&std::env::var(ENV_VAR).unwrap_or_default(), server)
}

fn enabled_from(raw: &str, server: &str) -> bool {
    let raw = raw.trim();
    if raw.is_empty() {
        return false;
    }
    if raw.eq_ignore_ascii_case("all")
        || raw == "*"
        || raw == "1"
        || raw.eq_ignore_ascii_case("true")
    {
        return true;
    }
    raw.split(',')
        .any(|part| part.trim().eq_ignore_ascii_case(server))
}

/// Tool definitions for the currently enabled direct providers.
pub fn tools() -> Vec<McpTool> {
    let mut tools = Vec::new();
    if enabled(WEB) {
        tools.push(McpTool {
            name: "render_validate".into(),
            call_name: "mcp__web__render_validate".into(),
            description: "Render a local HTML file or URL with Playwright and return a deterministic report: screenshot path, DOM overflow, text clipping, contrast failures, accessibility names, console/page errors, pixel metrics, and an optional baseline diff. Use this to check frontend work before claiming it is finished.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {"type": "string", "description": "Absolute HTML path, file://, or http(s) URL"},
                    "width": {"type": "integer", "default": 1440},
                    "height": {"type": "integer", "default": 900},
                    "full_page": {"type": "boolean", "default": false},
                    "baseline": {"type": "string", "description": "Optional previous screenshot path"}
                },
                "required": ["target"],
                "additionalProperties": false
            }),
        });
    }
    if enabled(ORCHESTRATOR) {
        tools.push(McpTool {
            name: "orchestrate".into(),
            call_name: "mcp__orchestrator__orchestrate".into(),
            description: "Run the full design pipeline on an image and a locked design spec: vision facts via Qwen3-VL, planning via Qwen3-Coder, deterministic validation, then PhotoCraft execution. Returns the report and export path.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "image": {"type": "string", "description": "Absolute path to the current PSD/PNG/JPEG/WebP."},
                    "spec": {"type": "string", "description": "Absolute path to the matching sirius.design/2 JSON spec."},
                    "requirement": {"type": "string", "description": "Concrete design change contract."}
                },
                "required": ["image", "spec", "requirement"],
                "additionalProperties": false
            }),
        });
    }
    tools
}

/// Dispatch a direct tool call, or return `None` when MCP should handle it.
pub async fn call(name: &str, arguments: &Value) -> Option<Result<String>> {
    match name {
        "mcp__web__render_validate" if enabled(WEB) => Some(web(arguments).await),
        "mcp__orchestrator__orchestrate" if enabled(ORCHESTRATOR) => {
            Some(orchestrator(arguments).await)
        }
        _ => None,
    }
}

struct DirectPaths {
    home: PathBuf,
}

impl DirectPaths {
    fn current() -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME is not set, so direct tool binaries cannot be located")?;
        Ok(Self { home })
    }
}

async fn web(arguments: &Value) -> Result<String> {
    web_with(arguments, &DirectPaths::current()?).await
}

async fn web_with(arguments: &Value, paths: &DirectPaths) -> Result<String> {
    let target = string_arg(arguments, "target")?;
    let width = arguments
        .get("width")
        .and_then(Value::as_i64)
        .unwrap_or(1440);
    let height = arguments
        .get("height")
        .and_then(Value::as_i64)
        .unwrap_or(900);
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let out = paths.home.join(".local/share/sirius-web/runs").join(stamp);
    tokio::fs::create_dir_all(&out)
        .await
        .with_context(|| format!("creating {}", out.display()))?;

    let mut command = Command::new(paths.home.join(".local/bin/sirius-render-validate"));
    command
        .arg(&target)
        .arg("--out")
        .arg(&out)
        .arg("--width")
        .arg(width.to_string())
        .arg("--height")
        .arg(height.to_string())
        .arg("--json");
    if arguments
        .get("full_page")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        command.arg("--full-page");
    }
    if let Some(baseline) = arguments.get("baseline").and_then(Value::as_str) {
        command.arg("--baseline").arg(baseline);
    }
    let report = run_json(command, Duration::from_secs(180), "sirius-render-validate").await?;
    Ok(serde_json::to_string(&report)?)
}

async fn orchestrator(arguments: &Value) -> Result<String> {
    orchestrator_with(arguments, &DirectPaths::current()?).await
}

async fn orchestrator_with(arguments: &Value, paths: &DirectPaths) -> Result<String> {
    let image = string_arg(arguments, "image")?;
    let spec = string_arg(arguments, "spec")?;
    let requirement = string_arg(arguments, "requirement")?;

    let mut command = Command::new(paths.home.join(".local/bin/sirius-orchestrator"));
    command
        .arg(&image)
        .arg(&spec)
        .arg("--requirement")
        .arg(&requirement);
    let report = run_json(command, Duration::from_secs(900), "sirius-orchestrator").await?;
    if report.get("pass").and_then(Value::as_bool) == Some(false) {
        bail!("direct orchestrator failed: {report}");
    }
    Ok(serde_json::to_string(&report)?)
}

async fn run_json(mut command: Command, timeout: Duration, label: &str) -> Result<Value> {
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .with_context(|| format!("{label} timed out"))??;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = stdout.trim();
    if text.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "{label} produced no report ({}): {}",
            output.status,
            tail(&stderr, 2000)
        );
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value) => Ok(value),
        Err(error) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "{label} returned invalid JSON: {error}; stderr: {}",
                tail(&stderr, 2000)
            )
        }
    }
}

fn string_arg(arguments: &Value, name: &str) -> Result<String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .with_context(|| format!("missing string argument `{name}`"))
}

fn tail(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().rev().take(limit).collect();
    chars.into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn direct_flag_parsing() {
        assert!(!enabled_from("", "web"));
        assert!(!enabled_from("orchestrator", "web"));
        assert!(enabled_from("web", "web"));
        assert!(enabled_from("web,orchestrator", "orchestrator"));
        assert!(enabled_from("all", "web"));
        assert!(enabled_from("1", "orchestrator"));
    }

    fn fake_binary(root: &std::path::Path, name: &str, body: &str) -> PathBuf {
        let bin = root.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = bin.join(name);
        let mut file = std::fs::File::create(&path).unwrap();
        use std::io::Write;
        write!(file, "#!/bin/sh\nprintf '%s\\n' '{}'\n", body).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
        path
    }

    #[tokio::test]
    async fn web_direct_returns_report() {
        let directory = tempfile::tempdir().unwrap();
        fake_binary(directory.path(), "sirius-render-validate", r#"{"ok":true}"#);
        let paths = DirectPaths {
            home: directory.path().to_path_buf(),
        };
        let result = web_with(&json!({"target": "/tmp/page.html"}), &paths)
            .await
            .unwrap();
        assert!(result.contains("\"ok\":true"));
    }

    #[tokio::test]
    async fn orchestrator_direct_reports_failure() {
        let directory = tempfile::tempdir().unwrap();
        fake_binary(
            directory.path(),
            "sirius-orchestrator",
            r#"{"pass":false,"reason":"bad"}"#,
        );
        let paths = DirectPaths {
            home: directory.path().to_path_buf(),
        };
        let error = orchestrator_with(
            &json!({"image": "a.png", "spec": "a.json", "requirement": "test"}),
            &paths,
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("direct orchestrator failed"));
    }
}
