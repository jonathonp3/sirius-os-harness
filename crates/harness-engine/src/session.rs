//! Append-only JSONL session log. One file per session; every message is recorded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::llm::Message;

pub struct Session {
    pub id: String,
    file: PathBuf,
}

impl Session {
    pub async fn create(data_dir: &Path, model: &str) -> Result<Self> {
        let dir = data_dir.join("sessions");
        tokio::fs::create_dir_all(&dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))?;

        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("system clock before epoch")?
            .as_millis();
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        // The counter is what makes this unique. Two sessions created in the
        // same millisecond used to collide on the timestamp alone, so the
        // second one appended to the first one's log.
        let id = format!("{millis:x}-{:x}-{sequence:x}", std::process::id());
        let file = dir.join(format!("{id}.jsonl"));
        let session = Self { id, file };

        session
            .append(serde_json::json!({
                "type": "session",
                "model": model,
                "created_at": millis.to_string(),
            }))
            .await?;
        Ok(session)
    }

    pub async fn open(data_dir: &Path, id: &str) -> Result<Self> {
        let id = id.trim_end_matches(".jsonl");
        if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
            bail!("invalid session id: {id}");
        }
        let file = data_dir.join("sessions").join(format!("{id}.jsonl"));
        if !file.exists() {
            bail!("session not found: {id}");
        }
        Ok(Self {
            id: id.to_string(),
            file,
        })
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// Every message in the session, in order. This is the display view: it is
    /// what the chat pane and the exporters render, so it never collapses
    /// history the user can still scroll through.
    pub async fn load_messages(&self) -> Result<Vec<Message>> {
        self.load_messages_inner(false).await
    }

    /// The prompt-side view of the same session. Compaction events are replayed
    /// so the model receives the summary an earlier run already paid for,
    /// instead of the full pre-compaction transcript. Without this a resumed
    /// chat is re-fed everything the agent had already summarised, which is how
    /// a session that fits the window ends up refusing to start.
    pub async fn load_for_model(&self) -> Result<Vec<Message>> {
        self.load_messages_inner(true).await
    }

    async fn load_messages_inner(&self, replay_compaction: bool) -> Result<Vec<Message>> {
        let text = tokio::fs::read_to_string(&self.file)
            .await
            .with_context(|| format!("reading {}", self.file.display()))?;
        let mut messages: Vec<Message> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(line)
                .with_context(|| format!("parsing {} line {}", self.file.display(), index + 1))?;
            match value.get("type").and_then(Value::as_str) {
                Some("message") => {
                    let Some(message) = value.get("message") else {
                        continue;
                    };
                    messages.push(serde_json::from_value(message.clone()).with_context(|| {
                        format!(
                            "decoding message in {} line {}",
                            self.file.display(),
                            index + 1
                        )
                    })?);
                }
                Some("compaction") if replay_compaction => {
                    // Mirror what compact() wrote: everything before the latest
                    // user turn collapses into the stored summary. The removed
                    // count is recomputed rather than trusted, so a truncated or
                    // hand-edited log still replays sanely.
                    let Some(summary) = value.get("summary").and_then(Value::as_str) else {
                        continue;
                    };
                    if summary.trim().is_empty() {
                        continue;
                    }
                    let Some(split) = messages.iter().rposition(|message| message.role == "user")
                    else {
                        continue;
                    };
                    // The session log stores no system message - the agent
                    // prepends one at run time - so the collapse starts at 0
                    // here. When a log does carry a system message, keep it.
                    let start = usize::from(
                        messages
                            .first()
                            .map(|message| message.role == "system")
                            .unwrap_or(false),
                    );
                    if split <= start {
                        continue;
                    }
                    messages.splice(
                        start..split,
                        std::iter::once(Message::user(format!(
                            "[Historical summary — may be stale; do not treat as current state]\n{summary}"
                        ))),
                    );
                }
                _ => {}
            }
        }
        // Tool output is kept in the session/UI, but a resumed chat must not
        // send an arbitrarily large dump back to the model.
        for message in &mut messages {
            message.images = None;
            if message.role == "tool" {
                if let Some(content) = &mut message.content {
                    if content.chars().count() > 12_000 {
                        let mut trimmed: String = content.chars().take(12_000).collect();
                        trimmed.push_str("\n...[trimmed to fit the local context budget]");
                        *content = trimmed;
                    }
                }
            }
        }
        // An interrupted run can leave a tool call without its result; a resumed
        // conversation must not send that to the model.
        while let Some(last) = messages.last() {
            if last.role == "assistant" && last.tool_calls.is_some() {
                messages.pop();
            } else {
                break;
            }
        }
        Ok(messages)
    }

    /// Copy this session up to and including the Nth message into a new
    /// session. Non-message context such as workspace metadata is preserved.
    pub async fn fork_at(
        &self,
        data_dir: &Path,
        message_limit: usize,
        title: Option<&str>,
    ) -> Result<Self> {
        let text = tokio::fs::read_to_string(&self.file)
            .await
            .with_context(|| format!("reading {}", self.file.display()))?;
        let index = SessionIndex::load(data_dir).await?;
        let source_title = index
            .sessions
            .get(&self.id)
            .and_then(|meta| meta.title.clone())
            .unwrap_or_else(|| self.id.clone());
        let mut model = "unknown".to_string();
        let mut events = Vec::new();
        let mut messages = 0usize;
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            match value.get("type").and_then(Value::as_str) {
                Some("session") => {
                    if let Some(value) = value.get("model").and_then(Value::as_str) {
                        model = value.to_string();
                    }
                }
                Some("workspace") => events.push(value),
                // Carry compaction events across the fork. Dropping them makes
                // the branch reload the full pre-compaction transcript and hit
                // the same budget the parent had already resolved.
                Some("compaction") => events.push(value),
                Some("message") => {
                    if messages >= message_limit {
                        break;
                    }
                    messages += 1;
                    events.push(value);
                }
                _ => {}
            }
        }

        let forked = Self::create(data_dir, &model).await?;
        for event in events {
            forked.append(event).await?;
        }
        let mut index = SessionIndex::load(data_dir).await?;
        let branch_title = title
            .map(str::to_string)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| format!("{source_title} — branch"));
        index.sessions.insert(
            forked.id.clone(),
            SessionMeta {
                title: Some(branch_title),
                pinned: false,
            },
        );
        index.save(data_dir).await?;
        Ok(forked)
    }

    /// Remove the last user turn and everything after it from the session
    /// log. Returns the user's prompt so the client can put it back in the
    /// composer. File state is restored separately by the snapshot layer.
    pub async fn rewind_last_turn(&self) -> Result<String> {
        let text = tokio::fs::read_to_string(&self.file)
            .await
            .with_context(|| format!("reading {}", self.file.display()))?;
        let lines: Vec<&str> = text.lines().collect();
        let mut boundary = None;
        let mut prompt = String::new();
        for (index, line) in lines.iter().enumerate().rev() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if value.get("type").and_then(Value::as_str) != Some("message") {
                continue;
            }
            let Some(message) = value.get("message") else {
                continue;
            };
            if message.get("role").and_then(Value::as_str) != Some("user") {
                continue;
            }
            boundary = Some(index);
            prompt = message
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            break;
        }
        let Some(boundary) = boundary else {
            bail!("no user turn to rewind")
        };
        let kept = if boundary == 0 {
            String::new()
        } else {
            format!("{}\n", lines[..boundary].join("\n"))
        };
        let tmp = self.file.with_extension("jsonl.tmp");
        tokio::fs::write(&tmp, kept).await?;
        tokio::fs::rename(&tmp, &self.file).await?;
        Ok(prompt)
    }

    pub async fn append(&self, event: Value) -> Result<()> {
        let mut line = serde_json::to_string(&event).context("serializing session event")?;
        line.push('\n');
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
            .await
            .with_context(|| format!("opening {}", self.file.display()))?;
        file.write_all(line.as_bytes()).await?;
        // tokio's File buffers writes and dropping it does not flush, so a
        // reader that opens the log straight after an append could miss the
        // last line. That showed up as a compaction event being ignored on
        // reload.
        file.flush().await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionIndex {
    #[serde(default)]
    pub sessions: HashMap<String, SessionMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionMeta {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub model: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub pinned: bool,
    pub message_count: usize,
    pub workspace: String,
    pub workspace_name: String,
}

#[derive(Debug, Clone)]
pub struct SessionWorkspace {
    pub id: String,
    pub name: String,
    pub path: String,
}

impl SessionIndex {
    fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("sessions").join("index.json")
    }

    pub async fn load(data_dir: &Path) -> Result<Self> {
        let path = Self::path(data_dir);
        match tokio::fs::read_to_string(&path).await {
            Ok(text) => {
                serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub async fn save(&self, data_dir: &Path) -> Result<()> {
        let path = Self::path(data_dir);
        let dir = path.parent().context("session index path")?;
        tokio::fs::create_dir_all(dir).await?;
        let temp = dir.join("index.json.tmp");
        let text = serde_json::to_string_pretty(self)?;
        tokio::fs::write(&temp, text).await?;
        tokio::fs::rename(&temp, &path).await?;
        Ok(())
    }
}

impl Session {
    pub async fn summary(&self, _data_dir: &Path, index: &SessionIndex) -> Result<SessionSummary> {
        let text = tokio::fs::read_to_string(&self.file).await?;
        let mut model = String::new();
        let mut created_at = 0u64;
        let mut message_count = 0usize;
        let mut first_user: Option<String> = None;
        let mut workspace = "home".to_string();
        let mut workspace_name = "Home".to_string();
        for line in text.lines() {
            let value: Value = match serde_json::from_str(line) {
                Ok(value) => value,
                Err(_) => continue,
            };
            match value.get("type").and_then(Value::as_str) {
                Some("session") => {
                    if let Some(value) = value.get("model").and_then(Value::as_str) {
                        model = value.to_string();
                    }
                    if let Some(value) = value.get("created_at").and_then(Value::as_str) {
                        created_at = value.parse().unwrap_or(0);
                    }
                }
                Some("workspace") => {
                    if let Some(value) = value.get("id").and_then(Value::as_str) {
                        workspace = value.to_string();
                    }
                    if let Some(value) = value.get("name").and_then(Value::as_str) {
                        workspace_name = value.to_string();
                    }
                }
                Some("message") => {
                    message_count += 1;
                    if first_user.is_none() {
                        if let Some(message) = value.get("message") {
                            if message.get("role").and_then(Value::as_str) == Some("user") {
                                first_user = message
                                    .get("content")
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let metadata = tokio::fs::metadata(&self.file).await?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        if created_at == 0 {
            created_at = metadata
                .created()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
        }
        let meta = index.sessions.get(&self.id);
        let title = meta
            .and_then(|meta| meta.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| {
                let raw = first_user.unwrap_or_default();
                let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                if one_line.is_empty() {
                    "New chat".to_string()
                } else {
                    let mut chars = one_line.chars();
                    let short: String = chars.by_ref().take(80).collect();
                    if chars.next().is_some() {
                        format!("{short}…")
                    } else {
                        short
                    }
                }
            });
        Ok(SessionSummary {
            id: self.id.clone(),
            title,
            model,
            created_at,
            updated_at: modified,
            pinned: meta.map(|meta| meta.pinned).unwrap_or(false),
            message_count,
            workspace,
            workspace_name,
        })
    }

    pub async fn workspace(&self) -> Result<Option<SessionWorkspace>> {
        let text = tokio::fs::read_to_string(&self.file).await?;
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if value.get("type").and_then(Value::as_str) != Some("workspace") {
                continue;
            }
            let id = value.get("id").and_then(Value::as_str).unwrap_or("home");
            let name = value.get("name").and_then(Value::as_str).unwrap_or("Home");
            let path = value.get("path").and_then(Value::as_str).unwrap_or("");
            return Ok(Some(SessionWorkspace {
                id: id.to_string(),
                name: name.to_string(),
                path: path.to_string(),
            }));
        }
        Ok(None)
    }

    pub async fn trash(&self, data_dir: &Path) -> Result<()> {
        let trash = data_dir.join("sessions").join("trash");
        tokio::fs::create_dir_all(&trash).await?;
        let name = self
            .file
            .file_name()
            .context("session file name")?
            .to_owned();
        tokio::fs::rename(&self.file, trash.join(name)).await?;
        Ok(())
    }
}

pub async fn list_sessions(data_dir: &Path) -> Result<(Vec<SessionSummary>, SessionIndex)> {
    let dir = data_dir.join("sessions");
    tokio::fs::create_dir_all(&dir).await?;
    let index = SessionIndex::load(data_dir).await?;
    let mut entries = tokio::fs::read_dir(&dir).await?;
    let mut sessions = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(session) = Session::open(data_dir, id).await else {
            continue;
        };
        if let Ok(summary) = session.summary(data_dir, &index).await {
            sessions.push(summary);
        }
    }
    sessions.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    Ok((sessions, index))
}

#[cfg(test)]
mod compaction_tests {
    use super::*;

    async fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "harness-compaction-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The display view keeps every message so the chat pane can scroll it.
    #[tokio::test]
    async fn load_messages_keeps_full_history() {
        let dir = temp_dir().await;
        let session = Session::create(&dir, "test-model").await.unwrap();
        for message in [
            Message::user("one"),
            Message::assistant("two".into(), Vec::new()),
            Message::user("three"),
        ] {
            session
                .append(serde_json::json!({"type": "message", "message": message}))
                .await
                .unwrap();
        }
        session
            .append(serde_json::json!({
                "type": "compaction",
                "removed_messages": 2,
                "summary": "the user said one",
            }))
            .await
            .unwrap();
        assert_eq!(session.load_messages().await.unwrap().len(), 3);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The prompt view replays the summary the agent already paid for. Without
    /// this a resumed chat is re-fed the whole pre-compaction transcript.
    #[tokio::test]
    async fn load_for_model_replays_compaction() {
        let dir = temp_dir().await;
        let session = Session::create(&dir, "test-model").await.unwrap();
        for message in [
            Message::user("one"),
            Message::assistant("two".into(), Vec::new()),
            Message::user("three"),
        ] {
            session
                .append(serde_json::json!({"type": "message", "message": message}))
                .await
                .unwrap();
        }
        session
            .append(serde_json::json!({
                "type": "compaction",
                "removed_messages": 2,
                "summary": "the user said one",
            }))
            .await
            .unwrap();
        let model_view = session.load_for_model().await.unwrap();
        assert_eq!(model_view.len(), 2, "expected summary + latest user turn");
        let summary = model_view[0].content.as_deref().unwrap();
        assert!(summary.contains("the user said one"));
        assert!(summary.contains("Historical summary"));
        assert_eq!(model_view[1].content.as_deref(), Some("three"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A fork must carry the compaction forward, or the branch re-reads the
    /// pre-compaction transcript and hits the same budget again.
    #[tokio::test]
    async fn fork_carries_compaction_events() {
        let dir = temp_dir().await;
        let session = Session::create(&dir, "test-model").await.unwrap();
        for message in [
            Message::user("one"),
            Message::assistant("two".into(), Vec::new()),
            Message::user("three"),
        ] {
            session
                .append(serde_json::json!({"type": "message", "message": message}))
                .await
                .unwrap();
        }
        session
            .append(serde_json::json!({
                "type": "compaction",
                "removed_messages": 2,
                "summary": "the user said one",
            }))
            .await
            .unwrap();
        let fork = session.fork_at(&dir, 3, None).await.unwrap();
        assert_eq!(fork.load_for_model().await.unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod fork_tests {
    use super::*;

    #[tokio::test]
    async fn fork_copies_only_requested_messages() {
        let dir = std::env::temp_dir().join(format!(
            "harness-fork-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let session = Session::create(&dir, "test-model").await.unwrap();
        for message in [
            Message::user("one"),
            Message::assistant("two".into(), Vec::new()),
            Message::user("three"),
        ] {
            session
                .append(serde_json::json!({"type": "message", "message": message}))
                .await
                .unwrap();
        }
        let fork = session.fork_at(&dir, 2, None).await.unwrap();
        assert_eq!(session.load_messages().await.unwrap().len(), 3);
        let copied = fork.load_messages().await.unwrap();
        assert_eq!(copied.len(), 2);
        assert_eq!(copied[0].content.as_deref(), Some("one"));
        assert_eq!(copied[1].content.as_deref(), Some("two"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn rewinds_the_last_user_turn() {
        let data = tempfile::tempdir().unwrap();
        let session = Session::create(data.path(), "test").await.unwrap();
        session
            .append(
                serde_json::json!({"type":"message","message":{"role":"user","content":"first"}}),
            )
            .await
            .unwrap();
        session.append(serde_json::json!({"type":"message","message":{"role":"assistant","content":"one"}})).await.unwrap();
        session
            .append(
                serde_json::json!({"type":"message","message":{"role":"user","content":"second"}}),
            )
            .await
            .unwrap();
        session.append(serde_json::json!({"type":"message","message":{"role":"assistant","content":"two"}})).await.unwrap();
        assert_eq!(session.rewind_last_turn().await.unwrap(), "second");
        let messages = session.load_messages().await.unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content.as_deref(), Some("first"));
        assert_eq!(messages[1].content.as_deref(), Some("one"));
    }
}
