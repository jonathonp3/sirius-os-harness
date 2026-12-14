//! The request prefix must be byte-identical from one turn to the next.
//!
//! Prompt caching only pays off when everything before the newest turn is the
//! same bytes it was last time. Two things broke that:
//!
//! 1. `requires_chunked_reasoning(prompt)` appended a block to the *system*
//!    message, so `messages[0]` changed whenever a question looked like a logic
//!    problem - and the cache died from token zero.
//! 2. The system profile carried `Updated:`, temperatures and free memory
//!    straight from a live snapshot, so any profile refresh rewrote
//!    `messages[0]` mid-conversation.
//!
//! These tests drive the real `agent::run` path against a mock server and
//! compare the wire bodies of two consecutive turns.

use std::sync::{Arc, Mutex, MutexGuard};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::session::Session;
use harness_engine::tools::ToolPolicy;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// `XDG_CONFIG_HOME` is process-wide, so the cases run one at a time.
static ENV_LOCK: Mutex<()> = Mutex::new(());

struct NullSink;
impl EventSink for NullSink {}

/// Serves text turns and records the JSON body of every request it sees.
async fn recording_server() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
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
                let body = sse_text("ok");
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
    (format!("http://{addr}/v1"), seen)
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
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 5,
                "total_tokens": 1005,
                "prompt_cache_hit_tokens": 900,
                "prompt_cache_miss_tokens": 100
            }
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
        max_steps: 2,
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

const LIVE_PROFILE: &str = "\
# Local Harness system profile

- Updated: 2026-12-03T02:56:49.433782+00:00
- Host: Wolf-359
- OS: Fedora Linux 45
- Memory: 30.45 GiB total, 11.35 GiB available
- VRAM 03:00.0: 7.98 GiB total, 7.68 GiB used
- GPU temps: edge=51.0°C, junction=51.0°C
- CPU temp: 51.9°C
- Storage /var/home: 780G total, 204G free (74% used)
- Services: llama-server=active
- VPN/PIA: connected=True

Use this as cached context.
";

fn system_message(body: &Value) -> String {
    body["messages"][0]["content"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn use_config_home(path: &std::path::Path) -> MutexGuard<'static, ()> {
    let guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    std::fs::create_dir_all(path.join("sirius-harness")).unwrap();
    std::env::set_var("XDG_CONFIG_HOME", path);
    guard
}

#[tokio::test]
async fn consecutive_turns_send_the_same_system_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let xdg = dir.path().join("config");
    let _env = use_config_home(&xdg);
    let profile_dir = xdg.join("sirius-harness");
    std::fs::write(profile_dir.join("system-profile.md"), LIVE_PROFILE).unwrap();

    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, seen) = recording_server().await;
    let session = Session::create(&data_dir, "mock").await.unwrap();

    // Turn one is a logic-style question, which is exactly what used to append
    // AUTO REASONING MODE to the system prompt.
    let first = agent::run(
        config(endpoint.clone(), &data_dir, &workspace),
        &session,
        "If 12 workers build 12 widgets in 12 minutes, how many workers build 100 widgets?",
        Vec::new(),
        &mut NullSink,
    )
    .await
    .expect("first turn must run");
    let usage = first.usage.as_ref().expect("usage must be parsed");
    assert_eq!(usage.cache_hit_tokens(), 900);
    assert_eq!(usage.cache_miss_tokens(), 100);
    assert!((usage.cache_hit_rate() - 0.9).abs() < 1e-9);

    // The profile is refreshed between turns, which used to rewrite the prefix.
    std::fs::write(
        profile_dir.join("system-profile.md"),
        LIVE_PROFILE
            .replace(
                "2026-12-03T02:56:49.433782+00:00",
                "2026-12-03T09:12:01.000000+00:00",
            )
            .replace("11.35 GiB available", "9.02 GiB available")
            .replace("51.9°C", "63.4°C"),
    )
    .unwrap();

    let history = session.load_for_model().await.unwrap();
    agent::run(
        config(endpoint, &data_dir, &workspace),
        &session,
        "thanks, now rename the file",
        history,
        &mut NullSink,
    )
    .await
    .expect("second turn must run");

    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 2, "expected one request per turn");
    let first_system = system_message(&requests[0]);
    let second_system = system_message(&requests[1]);

    assert_eq!(
        first_system, second_system,
        "the system prompt changed between turns, so every cached token after it is wasted"
    );
    // Match the profile *lines*, not bare words: the static rules mention VRAM
    // and storage too, and those lines are stable.
    for volatile in [
        "- Updated:",
        "- Memory:",
        "- VRAM ",
        "- GPU temps:",
        "- CPU temp:",
        "- Storage ",
        "- Services:",
        "- Session:",
        "- VPN/PIA:",
    ] {
        assert!(
            !first_system.contains(volatile),
            "`{volatile}` is volatile and must not sit in the cached prefix"
        );
    }
    assert!(
        first_system.contains("- Host: Wolf-359"),
        "stable facts must still reach the model"
    );
    assert!(
        !first_system.contains("AUTO REASONING MODE"),
        "the reasoning hint must not be appended to the system message"
    );
}

#[tokio::test]
async fn a_missing_profile_still_produces_a_usable_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let xdg = dir.path().join("config-empty");
    let _env = use_config_home(&xdg);

    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, seen) = recording_server().await;
    let session = Session::create(&data_dir, "mock").await.unwrap();
    agent::run(
        config(endpoint, &data_dir, &workspace),
        &session,
        "hello",
        Vec::new(),
        &mut NullSink,
    )
    .await
    .expect("a session with no profile must still run");

    let requests = seen.lock().unwrap();
    let system = system_message(&requests[0]);
    assert!(
        system.contains("No system profile collected yet"),
        "the model must be told the profile is missing instead of seeing an empty gap"
    );
}
