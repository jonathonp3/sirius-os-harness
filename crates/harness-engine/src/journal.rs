//! Durable orchestrator journal.
//!
//! Plans, spawns and child results are appended as JSONL under the per-session
//! agent-runs directory, and the whole child report is stored beside it. A
//! resumed orchestrator gets a compact journal block in its system prompt, so a
//! context reset does not lose what was planned, spawned or returned.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

fn base_root() -> PathBuf {
    std::env::var_os("HARNESS_AGENT_RUNS")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::config_root().join("agent-runs"))
        .join("sessions")
}

fn safe(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "session".to_string()
    } else {
        cleaned
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn append_at(root: &Path, session: &str, event: Value) -> std::io::Result<()> {
    let directory = root.join(safe(session));
    fs::create_dir_all(&directory)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("journal.jsonl"))?;
    writeln!(file, "{event}")?;
    Ok(())
}

pub fn append(session: &str, event: Value) {
    let _ = append_at(&base_root(), session, event);
}

pub fn plan(session: &str, plan_id: &str, objective: &str) {
    append(
        session,
        json!({
            "at": now(),
            "kind": "plan",
            "plan_id": plan_id,
            "objective": objective,
        }),
    );
}

pub fn spawn(session: &str, task_id: &str, plan_id: Option<&str>, task: &str, machine: &str) {
    append(
        session,
        json!({
            "at": now(),
            "kind": "spawn",
            "task_id": task_id,
            "plan_id": plan_id,
            "task": crate::orchestrator::summary(task, 240),
            "machine": machine,
        }),
    );
}

pub fn result(
    session: &str,
    task_id: &str,
    state: &str,
    summary: &str,
    report: &Path,
    branch: Option<&str>,
    workspace: Option<&Path>,
) {
    append(
        session,
        json!({
            "at": now(),
            "kind": "result",
            "task_id": task_id,
            "state": state,
            "summary": summary,
            "report": report.display().to_string(),
            "branch": branch,
            "workspace": workspace.map(|path| path.display().to_string()),
        }),
    );
}

pub fn merged(session: &str, branch: &str, state: &str, detail: &str) {
    append(
        session,
        json!({
            "at": now(),
            "kind": "merge",
            "branch": branch,
            "state": state,
            "detail": detail,
        }),
    );
}

/// Store the full child report so the capped summary can point at it.
pub fn write_report(session: &str, task_id: &str, text: &str) -> std::io::Result<PathBuf> {
    let directory = base_root().join(safe(session)).join("reports");
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{}.md", safe(task_id)));
    fs::write(&path, text)?;
    Ok(path)
}

fn format_block(entries: &[Value], budget: usize) -> String {
    let mut plans: Vec<String> = Vec::new();
    let mut tasks: Vec<String> = Vec::new();
    for entry in entries {
        match entry.get("kind").and_then(Value::as_str) {
            Some("plan") => plans.push(format!(
                "PLAN {}: {}",
                entry.get("plan_id").and_then(Value::as_str).unwrap_or("?"),
                entry.get("objective").and_then(Value::as_str).unwrap_or("")
            )),
            Some("spawn") => tasks.push(format!(
                "TASK {} [{}] plan={}: {}",
                entry.get("task_id").and_then(Value::as_str).unwrap_or("?"),
                entry
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("running"),
                entry.get("plan_id").and_then(Value::as_str).unwrap_or("-"),
                entry.get("task").and_then(Value::as_str).unwrap_or("")
            )),
            Some("merge") => tasks.push(format!(
                "MERGE {} [{}]: {}",
                entry.get("branch").and_then(Value::as_str).unwrap_or("?"),
                entry.get("state").and_then(Value::as_str).unwrap_or("?"),
                entry.get("detail").and_then(Value::as_str).unwrap_or("")
            )),
            Some("result") => {
                let branch = entry
                    .get("branch")
                    .and_then(Value::as_str)
                    .map(|branch| format!(" branch={branch}"))
                    .unwrap_or_default();
                let workspace = entry
                    .get("workspace")
                    .and_then(Value::as_str)
                    .map(|workspace| format!(" workspace={workspace}"))
                    .unwrap_or_default();
                let report = entry
                    .get("report")
                    .and_then(Value::as_str)
                    .map(|report| format!(" report={report}"))
                    .unwrap_or_default();
                tasks.push(format!(
                    "RESULT {} [{}]{branch}{workspace}{report}: {}",
                    entry.get("task_id").and_then(Value::as_str).unwrap_or("?"),
                    entry.get("state").and_then(Value::as_str).unwrap_or("?"),
                    entry.get("summary").and_then(Value::as_str).unwrap_or("")
                ));
            }
            _ => {}
        }
    }
    let mut lines = Vec::new();
    lines.push(
        "=== ORCHESTRATOR JOURNAL (durable, recovered after a context reset) ===".to_string(),
    );
    if !plans.is_empty() {
        lines.push("PLANS:".to_string());
        lines.extend(plans);
    }
    if !tasks.is_empty() {
        lines.push("TASKS AND RESULTS (oldest to newest):".to_string());
        lines.extend(tasks);
    }
    lines.push(
        "Continue from this state; do not redo completed tasks. The full reports are on disk."
            .to_string(),
    );
    lines.push("=== END ORCHESTRATOR JOURNAL ===".to_string());
    let mut text = lines.join("\n");
    if text.chars().count() > budget {
        let chars: Vec<char> = text.chars().collect();
        let tail: String = chars.iter().skip(chars.len() - budget).collect();
        text = format!("[earlier journal entries omitted]\n{}", tail);
    }
    text
}

/// Compact journal block for the system prompt, or `None` when empty.
pub fn block(session: &str, budget: usize) -> Option<String> {
    block_at(&base_root(), session, budget)
}

pub fn block_at(root: &Path, session: &str, budget: usize) -> Option<String> {
    let path = root.join(safe(session)).join("journal.jsonl");
    let text = fs::read_to_string(path).ok()?;
    let entries: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    if entries.is_empty() {
        return None;
    }
    Some(format_block(&entries, budget))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_round_trips_plans_and_results() {
        // Format only: the append helpers write under the real config root and
        // must not be exercised from a unit test.
        let entries = vec![
            json!({"kind":"plan","plan_id":"plan-1","objective":"rewrite the parser"}),
            json!({"kind":"spawn","task_id":"task-1","plan_id":"plan-1","task":"add a parser test","state":"running"}),
            json!({"kind":"result","task_id":"task-1","state":"complete","summary":"parser test added","report":"/tmp/report.md","branch":"agent/child-1","workspace":"/tmp/worktree"}),
        ];
        let text = format_block(&entries, 4_000);
        assert!(text.contains("PLAN plan-1"));
        assert!(text.contains("RESULT task-1 [complete]"));
        assert!(text.contains("report=/tmp/report.md"));
        assert!(text.contains("branch=agent/child-1"));
    }

    #[test]
    fn block_is_truncated_to_budget() {
        let entries: Vec<Value> = (0..20)
            .map(|index| {
                json!({"kind":"result","task_id":format!("task-{index}"),"state":"complete","summary":"x".repeat(200)})
            })
            .collect();
        let text = format_block(&entries, 500);
        assert!(text.chars().count() <= 540);
        assert!(text.contains("earlier journal entries omitted"));
    }
}
