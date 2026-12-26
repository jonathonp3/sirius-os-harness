//! A reasoning model can spend the whole completion budget in `reasoning_content`
//! and return an empty final message with `finish_reason: length`.
//!
//! The agent must not leave that as the answer. It retries the same turn once
//! with extended reasoning disabled and the retry's final text becomes the
//! response.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolProfile};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Default)]
struct CaptureSink {
    notices: Mutex<Vec<String>>,
    reasoning: Mutex<String>,
}

impl EventSink for CaptureSink {
    fn notice(&mut self, text: &str) {
        self.notices.lock().unwrap().push(text.to_string());
    }

    fn reasoning(&mut self, text: &str) {
        self.reasoning.lock().unwrap().push_str(text);
    }
}

async fn read_request(socket: &mut TcpStream) -> (String, Vec<u8>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8_192];
    loop {
        let read = match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => return (String::new(), Vec::new()),
            Ok(read) => read,
        };
        buffer.extend_from_slice(&chunk[..read]);
        let Some(head_end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
        let path = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_default()
            .to_string();
        let expected = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        if buffer.len() >= head_end + 4 + expected {
            return (path, buffer[head_end + 4..head_end + 4 + expected].to_vec());
        }
    }
}

async fn respond(socket: &mut TcpStream, content_type: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(header.as_bytes()).await;
    let _ = socket.write_all(body.as_bytes()).await;
    let _ = socket.flush().await;
}

fn sse(chunks: Vec<serde_json::Value>) -> String {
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
    sse(vec![
        serde_json::json!({
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": content }, "finish_reason": null }]
        }),
        serde_json::json!({
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }]
        }),
        serde_json::json!({
            "choices": [],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15 }
        }),
    ])
}

fn sse_reasoning_only() -> String {
    sse(vec![
        serde_json::json!({
            "choices": [{
                "index": 0,
                "delta": { "role": "assistant", "reasoning_content": "thinking before answering" },
                "finish_reason": null
            }]
        }),
        serde_json::json!({
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "length" }]
        }),
        serde_json::json!({
            "choices": [],
            "usage": { "prompt_tokens": 10, "completion_tokens": 128, "total_tokens": 138 }
        }),
    ])
}

async fn mock_server() -> (String, Arc<Mutex<Vec<(bool, bool)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let thinking = Arc::new(Mutex::new(Vec::new()));
    let recorded = thinking.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let recorded = recorded.clone();
            let calls = calls.clone();
            tokio::spawn(async move {
                let (path, body) = read_request(&mut socket).await;
                if path == "/tokenize" {
                    respond(&mut socket, "application/json", r#"{"count":100}"#).await;
                    return;
                }
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&body) {
                    let enable = value
                        .get("chat_template_kwargs")
                        .and_then(|kwargs| kwargs.get("enable_thinking"))
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let effort = value.get("reasoning_effort").is_some();
                    recorded.lock().unwrap().push((enable, effort));
                }
                let index = calls.fetch_add(1, Ordering::SeqCst);
                if index == 0 {
                    respond(&mut socket, "text/event-stream", &sse_reasoning_only()).await;
                } else {
                    respond(&mut socket, "text/event-stream", &sse_text("answer")).await;
                }
            });
        }
    });
    (format!("http://{addr}/v1"), thinking)
}

fn config(endpoint: String, data_dir: &std::path::Path, workspace: &std::path::Path) -> Config {
    Config {
        endpoint,
        model: "mock".into(),
        api_key: None,
        remote: false,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: 4,
        max_tokens: 128,
        temperature: 0.0,
        policy: ToolPolicy::ReadOnly,
        plugins: Arc::new(Vec::new()),
        mcp: Arc::new(Vec::new()),
        scopes: Default::default(),
        tool_profile: ToolProfile::Lean,
        approver: harness_engine::approval::deny(),
        dry_run: false,
        think: true,
        reasoning_effort: Some("high".into()),
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(
            ModelInfo { model: "mock".into(), n_ctx: 8_192, slots: 1 },
            8_192,
            128,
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
        mode: agent::AgentMode::Chat,
    }
}

#[tokio::test]
async fn empty_reasoning_turn_retries_without_extended_reasoning() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, requests) = mock_server().await;
    let config = config(endpoint, &data_dir, &workspace);
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let history = vec![Message::system("placeholder")];
    let mut sink = CaptureSink::default();

    let outcome = agent::run(config, &session, "say hi", history, &mut sink)
        .await
        .expect("the retry must produce a final answer");

    assert_eq!(outcome.content, "answer");
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "expected one retry after the empty length turn");
    assert_eq!(requests[0], (true, true), "the first pass uses extended reasoning");
    assert_eq!(requests[1], (false, false), "the retry disables extended reasoning");
    assert!(sink
        .notices
        .lock()
        .unwrap()
        .iter()
        .any(|notice| notice.contains("reasoning used the full output limit")));
    assert_eq!(sink.reasoning.lock().unwrap().as_str(), "thinking before answering");
}
