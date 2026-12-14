//! Local-only message feedback. Never sent to a model.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedbackEntry {
    pub session: String,
    pub message: String,
    pub rating: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub created_at: u64,
}

impl FeedbackEntry {
    pub fn new(
        session: impl Into<String>,
        message: impl Into<String>,
        rating: i8,
        reason: Option<String>,
    ) -> Self {
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        Self {
            session: session.into(),
            message: message.into(),
            rating,
            reason,
            created_at,
        }
    }
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("feedback.jsonl")
}

pub fn append(data_dir: &Path, entry: &FeedbackEntry) -> Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let line = serde_json::to_string(entry).context("serializing feedback")?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path(data_dir))
        .with_context(|| format!("opening {}", path(data_dir).display()))?;
    writeln!(file, "{line}")?;
    Ok(())
}

pub fn load(data_dir: &Path) -> Result<Vec<FeedbackEntry>> {
    let file = path(data_dir);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", file.display())),
    };
    let mut entries = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if let Ok(entry) = serde_json::from_str::<FeedbackEntry>(line) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Latest feedback for a message, if any.
pub fn latest_for(data_dir: &Path, session: &str, message: &str) -> Result<Option<FeedbackEntry>> {
    Ok(load(data_dir)?
        .into_iter()
        .rev()
        .find(|entry| entry.session == session && entry.message == message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_latest_feedback_locally() {
        let dir = std::env::temp_dir().join(format!(
            "harness-feedback-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        append(&dir, &FeedbackEntry::new("s1", "m1", 1, None)).unwrap();
        append(
            &dir,
            &FeedbackEntry::new("s1", "m1", -1, Some("wrong".into())),
        )
        .unwrap();
        let latest = latest_for(&dir, "s1", "m1").unwrap().unwrap();
        assert_eq!(latest.rating, -1);
        assert_eq!(latest.reason.as_deref(), Some("wrong"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
