//! Durable orchestration plans and spawn records.
//!
//! The ledger is deliberately append-only for task state. `plan.json` is the
//! stable plan header; `tasks.jsonl` and `decisions.jsonl` record every spawn
//! and state change. A new session can reconstruct what was dispatched without
//! relying on the chat transcript.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

static TASK_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub plan_id: String,
    pub objective: String,
    pub created_at: u64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub task_id: String,
    pub plan_id: String,
    pub parent_session: String,
    pub role: String,
    pub model: String,
    pub machine: String,
    pub objective: String,
    pub context_ref: String,
    pub context_hash: String,
    pub deliverable: String,
    pub acceptance_criteria: Vec<String>,
    pub max_turns: usize,
    pub max_tokens: u32,
    pub deadline_seconds: u64,
    pub keep_context_fixed: bool,
    pub prune_context: bool,
    pub state: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AsyncTaskSnapshot {
    pub task_id: String,
    pub parent_session: String,
    pub plan_id: String,
    pub state: String,
    pub model: String,
    pub machine: String,
    pub detail: String,
    pub result: Option<String>,
}

struct AsyncEntry {
    parent_session: String,
    plan_id: String,
    state: String,
    model: String,
    machine: String,
    detail: String,
    result: Option<String>,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Clone)]
pub struct AsyncRegistry {
    entries: Arc<Mutex<std::collections::HashMap<String, AsyncEntry>>>,
    events: broadcast::Sender<AsyncTaskSnapshot>,
}

impl AsyncRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AsyncTaskSnapshot> {
        self.events.subscribe()
    }

    pub fn global() -> &'static AsyncRegistry {
        static GLOBAL: std::sync::OnceLock<AsyncRegistry> = std::sync::OnceLock::new();
        GLOBAL.get_or_init(AsyncRegistry::default)
    }

    pub fn register(
        &self,
        task_id: &str,
        parent_session: &str,
        plan_id: &str,
        model: &str,
        machine: &str,
    ) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.insert(
            task_id.to_string(),
            AsyncEntry {
                parent_session: parent_session.to_string(),
                plan_id: plan_id.to_string(),
                state: "queued".to_string(),
                model: model.to_string(),
                machine: machine.to_string(),
                detail: String::new(),
                result: None,
                cancel: cancel.clone(),
                handle: None,
            },
        );
        drop(entries);
        self.emit(task_id);
        cancel
    }

    pub fn attach(&self, task_id: &str, handle: JoinHandle<()>) {
        if let Some(entry) = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(task_id)
        {
            entry.handle = Some(handle);
        }
    }

    pub fn set_running(&self, task_id: &str, detail: &str) {
        if let Some(entry) = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(task_id)
        {
            entry.state = "running".to_string();
            entry.detail = detail.to_string();
        }
        self.emit(task_id);
    }

    pub fn set_target(&self, task_id: &str, model: &str, machine: &str) {
        if let Some(entry) = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(task_id)
        {
            entry.model = model.to_string();
            entry.machine = machine.to_string();
        }
        self.emit(task_id);
    }

    pub fn finish(&self, task_id: &str, result: &str) {
        if let Some(entry) = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(task_id)
        {
            entry.state = if result.starts_with("subagent error:") {
                "failed"
            } else {
                "complete"
            }
            .to_string();
            entry.detail = summary(result, 240);
            entry.result = Some(result.to_string());
        }
        self.emit(task_id);
    }

    pub fn terminate(&self, task_id: &str) -> bool {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(entry) = entries.get_mut(task_id) else {
            return false;
        };
        entry.cancel.store(true, Ordering::Relaxed);
        if let Some(handle) = entry.handle.take() {
            handle.abort();
        }
        entry.state = "terminated".to_string();
        entry.detail = "terminated by orchestrator".to_string();
        drop(entries);
        self.emit(task_id);
        true
    }

    pub fn snapshot(&self) -> Vec<AsyncTaskSnapshot> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut result = entries
            .iter()
            .map(|(task_id, entry)| AsyncTaskSnapshot {
                task_id: task_id.clone(),
                parent_session: entry.parent_session.clone(),
                plan_id: entry.plan_id.clone(),
                state: entry.state.clone(),
                model: entry.model.clone(),
                machine: entry.machine.clone(),
                detail: entry.detail.clone(),
                result: entry.result.clone(),
            })
            .collect::<Vec<_>>();
        result.sort_by(|left, right| left.task_id.cmp(&right.task_id));
        result
    }

    pub fn active_count(&self) -> usize {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries
            .values()
            .filter(|entry| matches!(entry.state.as_str(), "queued" | "running"))
            .count()
    }

    pub fn snapshot_for_session(&self, session_id: &str) -> Vec<AsyncTaskSnapshot> {
        self.snapshot()
            .into_iter()
            .filter(|task| task.parent_session == session_id)
            .collect()
    }

    pub fn active_for_session(&self, session_id: &str) -> usize {
        self.snapshot_for_session(session_id)
            .iter()
            .filter(|task| matches!(task.state.as_str(), "queued" | "running"))
            .count()
    }

    pub async fn wait_for_session(&self, session_id: &str, timeout: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.active_for_session(session_id) == 0 {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    pub async fn wait(&self, timeout: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.active_count() == 0 {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    fn emit(&self, task_id: &str) {
        let snapshot = {
            let entries = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            entries.get(task_id).map(|entry| AsyncTaskSnapshot {
                task_id: task_id.to_string(),
                parent_session: entry.parent_session.clone(),
                plan_id: entry.plan_id.clone(),
                state: entry.state.clone(),
                model: entry.model.clone(),
                machine: entry.machine.clone(),
                detail: entry.detail.clone(),
                result: entry.result.clone(),
            })
        };
        if let Some(snapshot) = snapshot {
            let _ = self.events.send(snapshot);
        }
    }
}

impl Default for AsyncRegistry {
    fn default() -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            entries: Arc::new(Mutex::new(std::collections::HashMap::new())),
            events,
        }
    }
}

#[derive(Debug, Clone)]
struct SpawnSpec {
    task: String,
    task_id: Option<String>,
    role: String,
    model: Option<String>,
    machine: Option<String>,
    context_ref: Option<String>,
    deliverable: String,
    acceptance_criteria: Vec<String>,
    max_turns: usize,
    max_tokens: u32,
    deadline_seconds: u64,
    keep_context_fixed: bool,
    prune_context: bool,
}

impl SpawnSpec {
    fn parse(arguments: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(arguments).ok()?;
        let task = value.get("task")?.as_str()?.trim().to_string();
        if task.is_empty() {
            return None;
        }
        let acceptance_criteria = value
            .get("acceptance_criteria")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            task,
            task_id: value
                .get("task_id")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            role: value
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("reasoning")
                .to_string(),
            model: value
                .get("model")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            machine: value
                .get("machine")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            context_ref: value
                .get("context_ref")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            deliverable: value
                .get("deliverable")
                .and_then(Value::as_str)
                .unwrap_or("self-contained result report")
                .to_string(),
            acceptance_criteria,
            max_turns: value
                .get("max_turns")
                .and_then(Value::as_u64)
                .unwrap_or(24)
                .clamp(1, 64) as usize,
            max_tokens: value
                .get("max_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(4096)
                .clamp(1, 8192) as u32,
            deadline_seconds: value
                .get("deadline_seconds")
                .and_then(Value::as_u64)
                .unwrap_or(900)
                .clamp(15, 7200),
            keep_context_fixed: value
                .get("keep_context_fixed")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            prune_context: value
                .get("prune_context")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

#[derive(Clone)]
pub struct Ledger {
    root: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl Ledger {
    pub fn new() -> Self {
        let root = std::env::var_os("HARNESS_AGENT_RUNS")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::config_root().join("agent-runs"));
        Self {
            root,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn with_root(root: PathBuf) -> Self {
        Self {
            root,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn create_plan(&self, objective: &str) -> Result<Plan> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let plan_id = format!(
            "plan-{}-{}",
            timestamp_millis(),
            TASK_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let plan = Plan {
            plan_id: plan_id.clone(),
            objective: objective.trim().to_string(),
            created_at: timestamp_secs(),
            status: "active".to_string(),
        };
        let dir = self.plan_dir(&plan_id);
        fs::create_dir_all(dir.join("reports"))
            .with_context(|| format!("create plan directory {}", dir.display()))?;
        write_json(&dir.join("plan.json"), &plan)?;
        append_line(
            &dir.join("tasks.jsonl"),
            &serde_json::json!({
                "type": "plan_created",
                "plan_id": plan_id,
                "timestamp": timestamp_secs(),
            }),
        )?;
        append_line(
            &dir.join("decisions.jsonl"),
            &serde_json::json!({
                "type": "plan_created",
                "plan_id": plan_id,
                "objective": plan.objective,
                "timestamp": timestamp_secs(),
            }),
        )?;
        Ok(plan)
    }

    pub fn spawn(
        &self,
        plan_id: &str,
        parent_session: &str,
        spec: &Value,
        model: &str,
        machine: &str,
    ) -> Result<TaskRecord> {
        let parsed = SpawnSpec::parse(&spec.to_string())
            .ok_or_else(|| anyhow::anyhow!("missing or empty `task`"))?;
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let task_id = parsed.task_id.clone().unwrap_or_else(|| {
            format!(
                "task-{}-{}",
                timestamp_millis(),
                TASK_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            )
        });
        let context = parsed
            .context_ref
            .clone()
            .unwrap_or_else(|| parsed.task.clone());
        let context_hash = hex::encode(Sha256::digest(context.as_bytes()));
        let record = TaskRecord {
            task_id: task_id.clone(),
            plan_id: plan_id.to_string(),
            parent_session: parent_session.to_string(),
            role: parsed.role,
            model: parsed.model.unwrap_or_else(|| model.to_string()),
            machine: parsed.machine.unwrap_or_else(|| machine.to_string()),
            objective: parsed.task,
            context_ref: format!("session:{parent_session}/task:{task_id}"),
            context_hash,
            deliverable: parsed.deliverable,
            acceptance_criteria: parsed.acceptance_criteria,
            max_turns: parsed.max_turns,
            max_tokens: parsed.max_tokens,
            deadline_seconds: parsed.deadline_seconds,
            keep_context_fixed: parsed.keep_context_fixed,
            prune_context: parsed.prune_context,
            state: "dispatched".to_string(),
            created_at: timestamp_secs(),
        };
        self.ensure_plan(plan_id)?;
        append_line(
            &self.plan_dir(plan_id).join("tasks.jsonl"),
            &serde_json::json!({
                "type": "task_spawned",
                "timestamp": timestamp_secs(),
                "task": record,
            }),
        )?;
        Ok(record)
    }

    pub fn state(
        &self,
        plan_id: &str,
        task_id: &str,
        state: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        append_line(
            &self.plan_dir(plan_id).join("tasks.jsonl"),
            &serde_json::json!({
                "type": "task_state",
                "timestamp": timestamp_secs(),
                "task_id": task_id,
                "state": state,
                "reason": reason,
            }),
        )?;
        append_line(
            &self.plan_dir(plan_id).join("decisions.jsonl"),
            &serde_json::json!({
                "type": "task_state",
                "timestamp": timestamp_secs(),
                "task_id": task_id,
                "state": state,
                "reason": reason,
            }),
        )
    }

    pub fn report(&self, plan_id: &str, task_id: &str, report: &Value) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        write_json(
            &self
                .plan_dir(plan_id)
                .join("reports")
                .join(format!("{task_id}.json")),
            report,
        )
    }

    pub fn load_plan(&self, plan_id: &str) -> Result<Plan> {
        let path = self.plan_dir(plan_id).join("plan.json");
        let text =
            fs::read_to_string(&path).with_context(|| format!("read plan {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("parse plan {}", path.display()))
    }

    pub fn finish_plan(&self, plan_id: &str, status: &str) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut plan = self.load_plan(plan_id)?;
        plan.status = status.to_string();
        write_json(&self.plan_dir(plan_id).join("plan.json"), &plan)?;
        append_line(
            &self.plan_dir(plan_id).join("decisions.jsonl"),
            &serde_json::json!({
                "type": "plan_finished",
                "timestamp": timestamp_secs(),
                "plan_id": plan_id,
                "status": status,
            }),
        )
    }

    pub fn incomplete_plan_ids(&self) -> Result<Vec<String>> {
        let mut result = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Ok(result);
        };
        for entry in entries.flatten() {
            let path = entry.path().join("plan.json");
            let Ok(text) = fs::read_to_string(path) else {
                continue;
            };
            let Ok(plan) = serde_json::from_str::<Plan>(&text) else {
                continue;
            };
            if plan.status != "complete" {
                result.push(plan.plan_id);
            }
        }
        result.sort();
        Ok(result)
    }

    pub fn all_plan_ids(&self) -> Result<Vec<String>> {
        let mut result = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Ok(result);
        };
        for entry in entries.flatten() {
            if entry.path().join("plan.json").is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    result.push(name.to_string());
                }
            }
        }
        result.sort();
        Ok(result)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_plan(&self, plan_id: &str) -> Result<()> {
        let dir = self.plan_dir(plan_id);
        fs::create_dir_all(dir.join("reports"))
            .with_context(|| format!("create plan directory {}", dir.display()))?;
        if !dir.join("plan.json").is_file() {
            let plan = Plan {
                plan_id: plan_id.to_string(),
                objective: "implicit orchestrator plan".to_string(),
                created_at: timestamp_secs(),
                status: "active".to_string(),
            };
            write_json(&dir.join("plan.json"), &plan)?;
        }
        Ok(())
    }

    fn plan_dir(&self, plan_id: &str) -> PathBuf {
        self.root.join(plan_id)
    }
}

pub fn summary(text: &str, limit: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= limit {
        compact
    } else {
        let mut value: String = compact.chars().take(limit).collect();
        value.push('…');
        value
    }
}

fn timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn timestamp_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    fs::write(path, format!("{text}\n")).with_context(|| format!("write {}", path.display()))
}

fn append_line(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    writeln!(file, "{}", serde_json::to_string(value)?)
        .with_context(|| format!("append {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_and_terminates_tasks() {
        let registry = AsyncRegistry::new();
        let _ = registry.register("task-a", "session-a", "plan-a", "model", "pc2");
        let _ = registry.register("task-b", "session-b", "plan-b", "model", "pc3");
        assert_eq!(registry.snapshot_for_session("session-a").len(), 1);
        assert_eq!(registry.active_for_session("session-a"), 1);
        assert_eq!(registry.active_for_session("session-b"), 1);
        assert!(registry.terminate("task-a"));
        assert_eq!(registry.active_for_session("session-a"), 0);
        assert_eq!(registry.active_for_session("session-b"), 1);
    }

    #[test]
    fn records_spawn_and_state_durably() {
        let root = std::env::temp_dir().join(format!(
            "harness-orchestrator-test-{}-{}",
            std::process::id(),
            timestamp_millis()
        ));
        let ledger = Ledger::with_root(root.clone());
        let plan = ledger.create_plan("test plan").unwrap();
        let record = ledger
            .spawn(
                &plan.plan_id,
                "parent",
                &serde_json::json!({"task": "inspect the failure", "role": "review"}),
                "test-model",
                "pc2",
            )
            .unwrap();
        ledger
            .state(&plan.plan_id, &record.task_id, "complete", None)
            .unwrap();
        let text = fs::read_to_string(root.join(&plan.plan_id).join("tasks.jsonl")).unwrap();
        assert!(text.contains("task_spawned"));
        assert!(text.contains("complete"));
        assert_eq!(
            ledger.load_plan(&plan.plan_id).unwrap().objective,
            "test plan"
        );
        let _ = fs::remove_dir_all(root);
    }
}
