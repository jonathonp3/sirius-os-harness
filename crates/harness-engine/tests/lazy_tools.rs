//! Optional tool schemas must not be sent until the model asks for them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolProfile};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NullSink;
impl EventSink for NullSink {}

async fn recording_server(responses: Vec<String>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let hits = Arc::new(AtomicUsize::new(0));
    let sink = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let index = hits.fetch_add(1, Ordering::SeqCst);
            let response = responses.get(index).cloned().unwrap_or_default();
            let sink = sink.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 1 << 20];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                if let Some(pos) = request.find("\r\n\r\n") {
                    if let Ok(body) = serde_json::from_str::<Value>(&request[pos + 4..]) {
                        sink.lock().unwrap().push(body);
                    }
                }
                let body = response.into_bytes();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), seen)
}

fn sse_tool_call(name: &str, arguments: &str) -> String {
    let chunks = vec![
        serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion.chunk",
            "choices": [{
                "index": 0,
                "delta": {
                    "role": "assistant",
                    "tool_calls": [{
                        "index": 0,
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": name, "arguments": "" }
                    }]
                },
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
    tool_profile: ToolProfile,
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
        tool_profile,
        approver: harness_engine::approval::deny(),
        dry_run: false,
        think: false,
        reasoning_effort: None,
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(
            ModelInfo { model: "mock".into(), n_ctx: 32_768, slots: 1 },
            32_768,
            256,
        ),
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

fn tool_names(body: &Value) -> Vec<String> {
    body.get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|definition| {
            definition
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
        })
        .collect()
}

#[tokio::test]
async fn lean_default_loads_optional_tools_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, seen) = recording_server(vec![
        sse_tool_call("tool_search", r#"{"names":["remember"]}"#),
        sse_text("done"),
    ])
    .await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let mut sink = NullSink;
    let outcome = agent::run(
        config(endpoint, &data_dir, &workspace, ToolProfile::Lean),
        &session,
        "use the memory tool",
        Vec::<Message>::new(),
        &mut sink,
    )
    .await
    .expect("tool_search run should succeed");
    assert_eq!(outcome.content.trim(), "done");

    let requests = seen.lock().unwrap();
    assert!(requests.len() >= 2, "expected a second model call after tool_search");
    let first = tool_names(&requests[0]);
    assert!(first.iter().any(|name| name == "tool_search"));
    assert!(
        !first.iter().any(|name| name == "remember"),
        "optional tools must not ship in the initial lean request: {first:?}"
    );
    let second = tool_names(&requests[1]);
    assert!(second.iter().any(|name| name == "tool_search"));
    assert!(
        second.iter().any(|name| name == "remember"),
        "tool_search must add the requested tool schema: {second:?}"
    );
}

#[tokio::test]
async fn full_profile_still_ships_the_complete_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, seen) = recording_server(vec![sse_text("done")]).await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let mut sink = NullSink;
    agent::run(
        config(endpoint, &data_dir, &workspace, ToolProfile::Full),
        &session,
        "hello",
        Vec::<Message>::new(),
        &mut sink,
    )
    .await
    .expect("full-profile run should succeed");

    let requests = seen.lock().unwrap();
    let names = tool_names(&requests[0]);
    assert!(names.iter().any(|name| name == "remember"));
    assert!(!names.iter().any(|name| name == "tool_search"));
}

#[tokio::test]
async fn lean_default_discovers_skills_through_tool_search() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    let skill_dir = workspace.join(".localharness/skills/probe-skill");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: probe-skill\ndescription: Probe skill for on-demand discovery.\n---\n\n# Probe\n",
    )
    .unwrap();

    let (endpoint, seen) = recording_server(vec![
        sse_tool_call("tool_search", r#"{"query":"probe-skill"}"#),
        sse_text("done"),
    ])
    .await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let mut sink = NullSink;
    let outcome = agent::run(
        config(endpoint, &data_dir, &workspace, ToolProfile::Lean),
        &session,
        "find the probe skill",
        Vec::<Message>::new(),
        &mut sink,
    )
    .await
    .expect("skill discovery run should succeed");
    assert_eq!(outcome.content.trim(), "done");

    let requests = seen.lock().unwrap();
    let first = tool_names(&requests[0]);
    assert!(!first.iter().any(|name| name == "skill"));
    let second = tool_names(&requests[1]);
    assert!(second.iter().any(|name| name == "skill"));
    let tool_messages: Vec<String> = requests[1]["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|message| message.get("role").and_then(Value::as_str) == Some("tool"))
        .filter_map(|message| message.get("content").and_then(Value::as_str))
        .map(ToString::to_string)
        .collect();
    assert!(
        tool_messages
            .iter()
            .any(|text| text.contains("probe-skill") && text.contains("Matching skills")),
        "tool_search result should advertise the matching skill: {tool_messages:?}"
    );
}
