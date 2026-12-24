//! Deterministic two-step staged flow: future text must not enter the first
//! request, and complete_step must reset the context before step two.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::ToolPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NullSink;
impl EventSink for NullSink {}

async fn mock_server(responses: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let hits = Arc::new(AtomicUsize::new(0));
    let responses = Arc::new(responses);
    let record = bodies.clone();
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let index = counter.fetch_add(1, Ordering::SeqCst);
            let request = {
                let mut buffer = vec![0u8; 131_072];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                String::from_utf8_lossy(&buffer[..n]).to_string()
            };
            record.lock().unwrap().push(request);
            let body = responses
                .get(index)
                .cloned()
                .unwrap_or_else(|| responses.last().cloned().unwrap_or_default());
            tokio::spawn(async move {
                let payload = body.into_bytes();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&payload).await;
                let _ = socket.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), bodies, hits)
}

fn sse_tool_call(name: &str, arguments: &str) -> String {
    let chunks = [
        serde_json::json!({
            "id": "chatcmpl-1", "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "tool_calls": [{
                "index": 0, "id": "call_1", "type": "function",
                "function": { "name": name, "arguments": "" }
            }]}, "finish_reason": null }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1", "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": arguments } }] }, "finish_reason": null }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1", "object": "chat.completion.chunk",
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
        }),
        serde_json::json!({
            "id": "chatcmpl-1", "object": "chat.completion.chunk",
            "choices": [], "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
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

fn config(endpoint: String, data_dir: &std::path::Path, workspace: &std::path::Path) -> Config {
    Config {
        endpoint,
        model: "mock".into(),
        api_key: None,
        remote: false,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: 10,
        max_tokens: 256,
        temperature: 0.0,
        policy: ToolPolicy::ReadOnly,
        plugins: Arc::new(Vec::new()),
        mcp: Arc::new(Vec::new()),
        scopes: Default::default(),
        tool_profile: harness_engine::tools::ToolProfile::Lean,
        approver: harness_engine::approval::deny(),
        dry_run: false,
        think: false,
        reasoning_effort: None,
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(ModelInfo { model: "mock".into(), n_ctx: 32_768, slots: 1 }, 32_768, 256),
        cancel: None,
        depth: 0,
        max_depth: 1,
        max_children: 0,
        web: false,
        documents: false,
        allow_downloads: false,
        hide_tool_result_get: false,
        automation_mode: false,
        mode: harness_engine::agent::AgentMode::Chat,
    }
}

#[tokio::test]
async fn staged_steps_reset_context_and_hide_future_steps() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let prompt = format!(
        "<task-steps>{}</task-steps>\n\nDo the work.",
        serde_json::json!({
            "objective": "verify staged flow",
            "steps": [
                {"id":"1","task":"SECRET-ONE","test":"true"},
                {"id":"2","task":"SECRET-TWO","test":"true"}
            ]
        })
    );
    let responses = vec![
        sse_tool_call("complete_step", r#"{"summary":"step one done","tests":"true"}"#),
        sse_tool_call("complete_step", r#"{"summary":"step two done","tests":"true"}"#),
    ];
    let (endpoint, bodies, hits) = mock_server(responses).await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let mut sink = NullSink;

    let outcome = agent::run_with_images(
        config(endpoint, &data_dir, &workspace),
        &session,
        &prompt,
        Vec::<Message>::new(),
        Vec::new(),
        &mut sink,
    )
    .await
    .expect("staged flow should complete");

    assert!(outcome.content.contains("Completed staged task"));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "one model call per staged step");

    let bodies = bodies.lock().unwrap();
    assert!(bodies[0].contains("SECRET-ONE"), "step one must be visible");
    assert!(!bodies[0].contains("SECRET-TWO"), "future step must not enter the first request");
    assert!(bodies[1].contains("SECRET-TWO"), "step two must be visible after reset");
    assert!(!bodies[1].contains("SECRET-ONE"), "step one details must be gone after reset");
    drop(bodies);

    let log = tokio::fs::read_to_string(session.path()).await.unwrap();
    assert_eq!(log.matches("\"type\":\"step_complete\"").count(), 2);
}
