//! Step-scoped task execution.
//!
//! The harness holds the whole task. Only the current step and a bounded ledger
//! of completed steps enter the model context. Future steps are never shown.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct TaskStep {
    #[serde(default)]
    pub id: String,
    pub task: String,
    #[serde(default)]
    pub acceptance: Vec<String>,
    /// Optional command the harness runs before accepting complete_step.
    #[serde(default)]
    pub test: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskSpec {
    #[serde(default)]
    pub objective: String,
    pub steps: Vec<TaskStep>,
}

#[derive(Debug, Clone)]
pub struct StagedTask {
    pub spec: TaskSpec,
    pub current: usize,
    pub ledger: Vec<String>,
}

pub const OPEN: &str = "<task-steps>";
pub const CLOSE: &str = "</task-steps>";

/// Extract a `<task-steps>...</task-steps>` JSON block. Returns the visible
/// prompt with the block removed and the parsed task.
pub fn parse(prompt: &str) -> Option<(TaskSpec, String)> {
    let start = prompt.find(OPEN)?;
    let json_start = start + OPEN.len();
    let end = prompt[json_start..].find(CLOSE)? + json_start;
    let spec: TaskSpec = serde_json::from_str(prompt[json_start..end].trim()).ok()?;
    if spec.steps.is_empty() {
        return None;
    }
    let before = prompt[..start].trim_end();
    let after = prompt[end + CLOSE.len()..].trim_start();
    let visible = if before.is_empty() {
        after.to_string()
    } else if after.is_empty() {
        before.to_string()
    } else {
        format!("{before}\n\n{after}")
    };
    Some((spec, visible))
}

impl StagedTask {
    pub fn new(spec: TaskSpec) -> Self {
        Self {
            spec,
            current: 0,
            ledger: Vec::new(),
        }
    }

    pub fn current_step(&self) -> Option<&TaskStep> {
        self.spec.steps.get(self.current)
    }

    pub fn total(&self) -> usize {
        self.spec.steps.len()
    }

    pub fn current_test(&self) -> Option<&str> {
        self.current_step().and_then(|step| step.test.as_deref())
    }

    pub fn complete(&mut self, summary: String) {
        let step = self.current.saturating_add(1);
        let summary: String = summary.chars().take(1_200).collect();
        self.ledger.push(format!("Step {step}: {summary}"));
        self.current += 1;
    }

    pub fn finished(&self) -> bool {
        self.current >= self.spec.steps.len()
    }

    /// The complete model-visible context for the current step.
    pub fn prompt(&self) -> String {
        let Some(step) = self.current_step() else {
            return "All steps are complete. Return a concise final report.".to_string();
        };
        let mut out = String::new();
        if !self.spec.objective.trim().is_empty() {
            out.push_str("Objective: ");
            out.push_str(self.spec.objective.trim());
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "Current step {}/{}",
            self.current + 1,
            self.total()
        ));
        if !step.id.trim().is_empty() {
            out.push_str(&format!(" ({})", step.id.trim()));
        }
        out.push_str(":\n");
        out.push_str(step.task.trim());
        out.push('\n');
        if !step.acceptance.is_empty() {
            out.push_str("\nAcceptance:\n");
            for item in &step.acceptance {
                out.push_str("- ");
                out.push_str(item);
                out.push('\n');
            }
        }
        if !self.ledger.is_empty() {
            out.push_str("\nCompleted steps:\n");
            for item in &self.ledger {
                out.push_str("- ");
                out.push_str(item);
                out.push('\n');
            }
        }
        out.push_str("\nWork only on this step. When it is genuinely complete, call `complete_step` with a concise summary, changed files and the test result. Do not start the next step yourself.\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_task_and_hides_future_steps() {
        let prompt = "Do the work.\n<task-steps>{\"objective\":\"Build\",\"steps\":[{\"task\":\"one\",\"acceptance\":[\"a\"]},{\"task\":\"two\"}]}</task-steps>\nThen report.";
        let (spec, visible) = parse(prompt).unwrap();
        assert_eq!(visible, "Do the work.\n\nThen report.");
        let mut task = StagedTask::new(spec);
        let first = task.prompt();
        assert!(first.contains("one"));
        assert!(first.contains("Acceptance"));
        assert!(
            !first.contains("two"),
            "future step must not enter the prompt"
        );
        task.complete("done one".into());
        let second = task.prompt();
        assert!(second.contains("two"));
        assert!(second.contains("Step 1: done one"));
        assert!(second.contains("Current step 2/2"));
        assert!(!task.finished());
        task.complete("done two".into());
        assert!(task.finished());
    }
}
