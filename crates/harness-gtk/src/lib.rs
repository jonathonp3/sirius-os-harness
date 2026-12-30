//! Shared chat model and GTK renderer for the harness apps.

pub mod approval;
pub mod app;
pub mod code;
pub mod overflow;
pub mod palette;
pub mod paths;
pub mod provider;
pub mod scheme;
pub mod sessions;
pub mod settings;
pub mod shell;
pub mod spell;
pub mod theme;
pub mod view;

use harness_engine::feedback::FeedbackEntry;
use harness_engine::llm::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: String,
    pub added: usize,
    pub removed: usize,
    pub language: Option<String>,
    pub diff: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ToolView {
    pub name: String,
    pub arguments: String,
    pub result: Option<String>,
    pub file: Option<FileChange>,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    /// Stable identifier, currently derived from session + message index.
    pub id: String,
    pub index: usize,
    pub role: Role,
    pub content: String,
    pub reasoning: Option<String>,
    pub tools: Vec<ToolView>,
    pub feedback: Option<FeedbackEntry>,
}

impl ChatMessage {
    /// Build a UI model from persisted engine messages.
    pub fn from_history(session: &str, messages: &[Message]) -> Vec<Self> {
        let mut result = Vec::new();
        for (index, message) in messages.iter().enumerate() {
            let role = match message.role.as_str() {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                "tool" => Role::Tool,
                _ => continue,
            };
            result.push(Self {
                id: format!("{session}:{index}"),
                index,
                role,
                content: message.content.clone().unwrap_or_default(),
                reasoning: None,
                tools: Vec::new(),
                feedback: None,
            });
        }
        result
    }

    pub fn with_feedback(mut self, feedback: Option<FeedbackEntry>) -> Self {
        self.feedback = feedback;
        self
    }
}

/// Message actions exposed by the shared GTK view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
    Copy,
    ThumbsUp,
    ThumbsDown,
    Branch,
    OpenFile,
}
