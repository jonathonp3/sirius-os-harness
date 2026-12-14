//! A long chat must survive a resume.
//!
//! The reported failure was a session that resumed and immediately refused to
//! start: "prompt (~1043829 tokens) exceeds the local budget (1036288)". Three
//! separate defects combined to produce it.
//!
//! 1. `load_messages` skipped `compaction` events, so the prompt was rebuilt
//!    from the full pre-compaction transcript even though the agent had already
//!    paid to summarise it.
//! 2. The drop-oldest-turns loop in `Governor::fit` stopped at the first user
//!    message - always index 1 in a resumed history - and dropped nothing.
//! 3. The estimator divided by 2 chars/token against a real density of ~3.2,
//!    so it overstated the prompt by 1.6x and rejected prompts that fit.
//!
//! These tests drive the real `agent::run` path against a mock server and the
//! real on-disk session log, so a regression in any of the three is caught.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::ToolPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NullSink;
impl EventSink for NullSink {}

/// Points `config_root()` at an empty directory for the whole test binary.
///
/// The system prompt carries the collected profile and is charged against the
/// prompt budget these tests exercise, so reading the developer's real
/// `~/.config/sirius-harness` made the suite depend on whether they had ever
/// run `plugin__system_profile`. A machine with a profile pushed the resumed
/// prompt over the window, the agent had to compact a second time, and
/// `resumed_chat_over_budget_replays_compaction_and_runs` saw two model calls
/// where one is correct. CI has no profile, which is why it only failed here.
static CONFIG_HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

fn isolate_config_root() {
    CONFIG_HOME.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sirius-harness")).unwrap();
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        dir
    });
}

/// Serves one plain-text SSE turn and counts requests.
async fn mock_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let body = sse_text("resumed");
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), hits)
}

fn sse_text(content: &str) -> String {
    let chunks = vec![
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": content }, "finish_reason": null }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
        }),
    ];
    let mut body = String::new();
    for chunk in chunks {
        body.push_str("data: ");
        body.push_str(&chunk.to_string());
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

fn config(
    endpoint: String,
    data_dir: &std::path::Path,
    workspace: &std::path::Path,
    context: usize,
) -> Config {
    Config {
        endpoint,
        model: "mock".into(),
        api_key: None,
        remote: false,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: 4,
        max_tokens: 256,
        temperature: 0.0,
        policy: ToolPolicy::ReadOnly,
        plugins: Arc::new(Vec::new()),
        mcp: Arc::new(Vec::new()),
        scopes: Default::default(),
        approver: harness_engine::approval::deny(),
        dry_run: false,
        think: false,
        reasoning_effort: None,
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(
            ModelInfo {
                model: "mock".into(),
                n_ctx: context,
                slots: 1,
            },
            context,
            256,
        ),
        cancel: None,
        depth: 0,
        max_depth: 1,
        max_children: 0,
        web: false,
        allow_downloads: false,
        hide_tool_result_get: false,
        automation_mode: false,
        mode: harness_engine::agent::AgentMode::Chat,
    }
}

/// Builds a session whose raw transcript is far larger than the window, but
/// which carries a compaction event covering most of it - exactly the shape
/// that locked the user out.
async fn oversized_session_with_compaction(dir: &std::path::Path) -> Session {
    let session = Session::create(dir, "mock").await.unwrap();
    let filler = "log line: the build printed a great deal of output here. ".repeat(400);

    // Twelve old turns, each big enough that the raw transcript cannot fit.
    for turn in 0..12 {
        session
            .append(serde_json::json!({"type": "message", "message": Message::user(format!("old question {turn}"))}))
            .await
            .unwrap();
        session
            .append(serde_json::json!({"type": "message", "message": Message::assistant(filler.clone(), Vec::new())}))
            .await
            .unwrap();
    }
    // The current turn, then the compaction the agent wrote while running it:
    // everything before the latest user message collapses into the summary.
    session
        .append(serde_json::json!({"type": "message", "message": Message::user("and now?")}))
        .await
        .unwrap();
    session
        .append(serde_json::json!({
            "type": "compaction",
            "removed_messages": 24,
            "summary": "The user investigated build output across twelve turns; no decision was reached.",
        }))
        .await
        .unwrap();
    session
}

#[tokio::test]
async fn resumed_chat_over_budget_replays_compaction_and_runs() {
    isolate_config_root();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let session = oversized_session_with_compaction(&data_dir).await;

    // A deliberately tight window: the raw 12-turn transcript cannot fit, but
    // the compacted view can.
    let (endpoint, hits) = mock_server().await;
    let config = config(endpoint, &data_dir, &workspace, 8_192);

    let history = session.load_for_model().await.unwrap();
    assert!(
        history.len() == 2,
        "expected summary + latest turn, got {} messages",
        history.len()
    );

    let mut sink = NullSink;
    let outcome = agent::run(config, &session, "continue", history, &mut sink).await;
    let outcome = outcome.expect("resumed chat must run instead of failing on the prompt budget");
    assert_eq!(outcome.content, "resumed");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "the model was never called");
}

/// The display view must stay complete. Collapsing it would silently delete
/// history the user can still scroll in the chat pane.
#[tokio::test]
async fn display_view_keeps_every_message_after_compaction() {
    isolate_config_root();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();

    let session = oversized_session_with_compaction(&data_dir).await;
    let display = session.load_messages().await.unwrap();
    let model = session.load_for_model().await.unwrap();

    assert_eq!(
        display.len(),
        25,
        "display view must keep all 12 turns + the latest turn"
    );
    assert!(
        model.len() < display.len(),
        "model view must be the compacted one"
    );
}

/// A resumed history is `[system, user, ...]`. The old loop bailed at index 1
/// and dropped nothing, so this must now shed turns instead of failing.
#[tokio::test]
async fn governor_drops_turns_from_a_resumed_history() {
    let governor = Governor::new(
        ModelInfo {
            model: "mock".into(),
            n_ctx: 8_192,
            slots: 1,
        },
        8_192,
        256,
    );
    let filler = "x".repeat(6_000);
    let mut messages = vec![Message::system("system")];
    for turn in 0..10 {
        messages.push(Message::user(format!("turn {turn} {filler}")));
        messages.push(Message::assistant("ok".into(), Vec::new()));
    }
    let before = governor.estimate(&messages, &[]);
    assert!(
        before > governor.prompt_budget(),
        "test history must start over budget"
    );

    let report = governor.fit(&mut messages, &[]);
    assert!(report.dropped_turns > 0, "no turns were dropped");
    assert!(
        report.estimate <= report.budget,
        "still over budget after fit"
    );
    assert_eq!(messages[0].role, "system");
    assert_eq!(
        messages[1].role, "user",
        "history must still start with a user turn"
    );
}
