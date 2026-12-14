//! Verifies that exhausting the tool-step budget produces a usable final answer
//! instead of a bare error.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::ToolPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NullSink;
impl EventSink for NullSink {}

/// Serves a fixed set of OpenAI-compatible chat responses, one per request.
async fn mock_server(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let responses = Arc::new(responses);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let index = counter.fetch_add(1, Ordering::SeqCst);
            let body = responses
                .get(index)
                .cloned()
                .unwrap_or_else(|| responses.last().cloned().unwrap_or_default());
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let _ = socket.read(&mut buffer).await;
                let payload = body.into_bytes();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&payload).await;
                let _ = socket.flush().await;
            });
        }
    });

    (format!("http://{addr}/v1"), hits)
}

/// Builds an SSE body for a tool-call turn.
fn sse_tool_call(name: &str, arguments: &str) -> String {
    let chunks = vec![
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{
                "index": 0,
                "delta": { "role": "assistant", "tool_calls": [{
                    "index": 0,
                    "id": "call_1",
                    "type": "function",
                    "function": { "name": name, "arguments": "" }
                }]},
                "finish_reason": null
            }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{
                "index": 0,
                "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": arguments } }] },
                "finish_reason": null
            }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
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

/// Builds an SSE body for a plain text turn.
fn sse_text(content: &str) -> String {
    let chunks = vec![
        serde_json::json!({
            "id": "chatcmpl-2",
            "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": content }, "finish_reason": null }]
        }),
        serde_json::json!({
            "id": "chatcmpl-2",
            "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }]
        }),
        serde_json::json!({
            "id": "chatcmpl-2",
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
    max_steps: usize,
) -> Config {
    Config {
        endpoint,
        model: "mock".into(),
        api_key: None,
        remote: false,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps,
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
                n_ctx: 32_768,
                slots: 1,
            },
            32_768,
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

#[tokio::test]
async fn step_limit_yields_a_final_answer_instead_of_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    // Every step asks for a tool; the post-limit wrap-up call returns prose.
    let mut responses = Vec::new();
    for _ in 0..2 {
        responses.push(sse_tool_call("list_dir", r#"{"path":"."}"#));
    }
    responses.push(sse_text(
        "Completed: nothing yet. Remaining: finish the task.",
    ));

    let (endpoint, hits) = mock_server(responses).await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let mut sink = NullSink;

    let outcome = agent::run_with_images(
        config(endpoint, &data_dir, &workspace, 2),
        &session,
        "do the thing",
        Vec::<Message>::new(),
        Vec::new(),
        &mut sink,
    )
    .await;

    let outcome = outcome.expect("step limit must not surface as an error");
    eprintln!(
        "DEBUG hits={} content={:?}",
        hits.load(Ordering::SeqCst),
        outcome.content
    );
    assert!(
        outcome.content.contains("Completed: nothing yet"),
        "expected the wrap-up text, got: {}",
        outcome.content
    );
    assert!(
        outcome.content.contains("2-step tool limit"),
        "expected the limit to be disclosed, got: {}",
        outcome.content
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "two tool steps plus one wrap-up call"
    );
}
