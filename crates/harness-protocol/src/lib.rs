//! Shared harness event contract.

#[derive(Debug, Clone)]
pub enum SseEvent {
    Session(String),
    Queued {
        position: usize,
        slots: usize,
    },
    Token(String),
    Reasoning(String),
    Step(usize),
    ToolCall {
        name: String,
        arguments: String,
    },
    ToolResult {
        chars: usize,
        preview: String,
    },
    Notice(String),
    Subagent {
        task_id: String,
        state: String,
        detail: String,
    },
    Approval {
        id: String,
        name: String,
        arguments: String,
        reason: String,
    },
    Done {
        session: String,
        prompt_tokens: u64,
        completion_tokens: u64,
        cached_tokens: u64,
    },
    Error {
        message: String,
    },
}
