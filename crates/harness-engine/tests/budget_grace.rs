//! A prompt the estimator rejects must still run if the server says it fits.
//!
//! Reported from Vega (and Lyra, which launches the same binary):
//!
//! ```text
//! Error: prompt (~30397 tokens) exceeds the local budget (30208).
//! ```
//!
//! The message blamed pasted content, but 30208 is just `32768 - (512 + 2048)`:
//! the local model's window, Vega's 512-token reserve and the safety margin. The
//! prompt was refused on `Governor::estimate`, which divides by a flat 3
//! chars/token. Measured against the same llama-server tokenizer, Rust source is
//! 4.11 chars/token and dense log output is 2.25, so the estimate overstates a
//! code-heavy prompt by 1.37x - a 30397 estimate can be ~22k tokens that fit
//! with thousands to spare.
//!
//! Worse, by the time it refused, `fit` had already shortened the current input
//! and the system prompt to recover from an overflow that did not exist. Those
//! two stages are now gated behind `fit_stage(.., final_trim)` and only run once
//! the server's own count agrees the prompt is too large.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use harness_engine::agent::{self, Config, EventSink};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::llm::Message;
use harness_engine::session::Session;
use harness_engine::tools::ToolPolicy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Records notices so a test can assert what the agent told the user.
#[derive(Default)]
struct CaptureSink {
    notices: Mutex<Vec<String>>,
    expand_to: Option<usize>,
}

impl CaptureSink {
    fn notices(&self) -> Vec<String> {
        self.notices.lock().unwrap().clone()
    }
}

impl EventSink for CaptureSink {
    fn notice(&mut self, text: &str) {
        self.notices.lock().unwrap().push(text.to_string());
    }

    fn request_context(
        &mut self,
        _session: &str,
        _required: usize,
        _current_limit: usize,
    ) -> Option<usize> {
        self.expand_to
    }
}

/// A prompt whose *estimate* is far over budget: 30k chars / 3 is ~10k tokens
/// against a budget of 7424.
const OVERSIZED: usize = 30_000;

/// 8192 window, 256 completion reserve -> (8192/16) = 512 safety -> budget 7424.
const CONTEXT: usize = 8_192;
const BUDGET: usize = CONTEXT - 256 - 512;

/// Serves `/tokenize` with a fixed count and one SSE turn, and counts model calls.
///
/// `exact` is what the fake server claims the prompt really costs, which is the
/// valve under test: below the budget the turn must run untouched, above it the
/// agent must trim and then refuse.
async fn mock_server(exact: usize) -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let turns = Arc::new(AtomicUsize::new(0));
    let tokenize_calls = Arc::new(AtomicUsize::new(0));
    let (turn_counter, token_counter) = (turns.clone(), tokenize_calls.clone());

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let (turn_counter, token_counter) = (turn_counter.clone(), token_counter.clone());
            tokio::spawn(async move {
                let path = read_request(&mut socket).await;
                if path == "/tokenize" {
                    token_counter.fetch_add(1, Ordering::SeqCst);
                    let body = serde_json::json!({ "count": exact }).to_string();
                    respond(&mut socket, "application/json", &body).await;
                    return;
                }
                turn_counter.fetch_add(1, Ordering::SeqCst);
                respond(&mut socket, "text/event-stream", &sse_text("fits")).await;
            });
        }
    });

    (format!("http://{addr}/v1"), turns, tokenize_calls)
}

/// Reads until the request head and its declared body have arrived, and returns
/// the request path. A prompt of 30k chars arrives in several packets, so a
/// single `read` would answer before the body finished and reqwest would see a
/// broken pipe instead of the token count.
async fn read_request(socket: &mut TcpStream) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8_192];
    loop {
        let read = match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        buffer.extend_from_slice(&chunk[..read]);
        let Some(head_end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
            if buffer.len() > 1 << 22 {
                break;
            }
            continue;
        };
        let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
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
            return head
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or_default()
                .to_string();
        }
    }
    String::new()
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

fn config(endpoint: String, data_dir: &std::path::Path, workspace: &std::path::Path) -> Config {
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
        tool_profile: harness_engine::tools::ToolProfile::Lean,
        approver: harness_engine::approval::deny(),
        dry_run: false,
        think: false,
        reasoning_effort: None,
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(
            ModelInfo { model: "mock".into(), n_ctx: CONTEXT, slots: 1 },
            CONTEXT,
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

/// The exact scenario Vega hit: the estimate is ~1.35x the budget, the real
/// count fits, and the turn must run without touching the prompt.
#[tokio::test]
async fn estimate_over_budget_but_measured_fits_runs_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, turns, tokenize_calls) = mock_server(BUDGET / 2).await;
    let config = config(endpoint, &data_dir, &workspace);
    let governor = config.governor.clone();
    let session = Session::create(&data_dir, "mock").await.unwrap();

    let pasted = "x".repeat(OVERSIZED);
    // run() replaces messages[0] with the real system prompt and appends the
    // prompt as the only user turn, so compact() bails at index 1 instead of
    // spending a model call before the budget check.
    let history = vec![Message::system("placeholder")];
    // The premise: the estimator alone would have refused this turn.
    let estimate = governor.estimate(
        &[Message::system("you are a careful engineer"), Message::user(pasted.clone())],
        &[],
    );
    assert!(
        estimate > BUDGET,
        "test is not exercising the bug: estimate {estimate} <= budget {BUDGET}"
    );

    let mut sink = CaptureSink::default();
    let outcome = agent::run(config, &session, &pasted, history, &mut sink).await;

    let outcome = outcome.expect("a prompt the server can fit must not be refused");
    assert_eq!(outcome.content, "fits");
    assert_eq!(turns.load(Ordering::SeqCst), 1, "the model must be called once");
    assert!(
        tokenize_calls.load(Ordering::SeqCst) >= 1,
        "the agent must consult the server instead of refusing on the estimate"
    );
    let notices = sink.notices();
    assert!(
        notices.iter().any(|notice| notice.contains("measured tokens")),
        "the rescue must be visible in the transcript, saw {notices:?}"
    );
    assert!(
        !notices.iter().any(|notice| notice.contains("shortened the current input")),
        "content must not be trimmed when the measured count fits, saw {notices:?}"
    );
    assert!(
        !notices.iter().any(|notice| notice.contains("shortened system instructions")),
        "the system prompt must not be trimmed when the measured count fits, saw {notices:?}"
    );
}

/// The other half: when the server confirms the prompt really is too large, the
/// agent trims, re-checks, and only then refuses - and never calls the model.
#[tokio::test]
async fn measured_over_budget_trims_then_refuses_with_the_real_count() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, turns, _) = mock_server(BUDGET * 2).await;
    let config = config(endpoint, &data_dir, &workspace);
    let session = Session::create(&data_dir, "mock").await.unwrap();

    let pasted = "x".repeat(OVERSIZED);
    // run() replaces messages[0] with the real system prompt and appends the
    // prompt as the only user turn, so compact() bails at index 1 instead of
    // spending a model call before the budget check.
    let history = vec![Message::system("placeholder")];

    let mut sink = CaptureSink::default();
    let error = match agent::run(config, &session, &pasted, history, &mut sink).await {
        Ok(_) => panic!("a prompt the server cannot fit must be refused"),
        Err(error) => error,
    };

    let message = format!("{error:#}");
    assert!(
        message.contains("exceeds the local budget"),
        "unexpected error: {message}"
    );
    // The count is the server's, so there is no "~" hedging it.
    assert!(
        message.contains(&format!("prompt ({} tokens)", BUDGET * 2)),
        "the refusal must quote the measured count, got: {message}"
    );
    assert_eq!(turns.load(Ordering::SeqCst), 0, "an over-budget prompt must not reach the model");
    assert!(
        sink.notices().iter().any(|notice| notice.contains("shortened the current input")),
        "the current input should be shortened before giving up"
    );
}

#[tokio::test]
async fn context_request_expands_window_and_continues() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let workspace = dir.path().join("ws");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();

    let (endpoint, turns, _) = mock_server(BUDGET * 2).await;
    let config = config(endpoint, &data_dir, &workspace);
    let session = Session::create(&data_dir, "mock").await.unwrap();
    let pasted = "x".repeat(OVERSIZED);
    let history = vec![Message::system("placeholder")];

    let mut sink = CaptureSink {
        expand_to: Some(16_384),
        ..Default::default()
    };
    let outcome = agent::run(config, &session, &pasted, history, &mut sink)
        .await
        .expect("a context expansion must let the same run continue");

    assert_eq!(outcome.content, "fits");
    assert_eq!(turns.load(Ordering::SeqCst), 1, "the model must run once after expansion");
    assert!(
        sink.notices().iter().any(|notice| notice.contains("memory-profile expansion")),
        "the expansion must be reported, saw {:?}",
        sink.notices()
    );
}
