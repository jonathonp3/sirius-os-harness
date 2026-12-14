//! Minimal streaming client for llama.cpp's OpenAI-compatible chat endpoint.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub function: FunctionCall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<String>>,
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            images: None,
        }
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            images: None,
        }
    }

    pub fn user_with_images(text: impl Into<String>, images: Vec<String>) -> Self {
        let images = if images.is_empty() {
            None
        } else {
            Some(images)
        };
        Self {
            role: "user".into(),
            content: Some(text.into()),
            tool_calls: None,
            tool_call_id: None,
            images,
        }
    }

    pub fn assistant(content: String, tool_calls: Vec<ToolCall>) -> Self {
        let content = if content.is_empty() {
            None
        } else {
            Some(content)
        };
        let tool_calls = if tool_calls.is_empty() {
            None
        } else {
            Some(tool_calls)
        };
        Self {
            role: "assistant".into(),
            content,
            tool_calls,
            tool_call_id: None,
            images: None,
        }
    }

    pub fn to_wire(&self) -> Value {
        let mut value = json!({ "role": self.role });
        if let Some(images) = &self.images {
            let mut content = Vec::new();
            if let Some(text) = &self.content {
                content.push(json!({ "type": "text", "text": text }));
            }
            for image in images {
                content.push(json!({ "type": "image_url", "image_url": { "url": image } }));
            }
            value["content"] = Value::Array(content);
        } else if let Some(content) = &self.content {
            value["content"] = Value::String(content.clone());
        }
        if let Some(tool_calls) = &self.tool_calls {
            value["tool_calls"] = serde_json::to_value(tool_calls).unwrap_or(Value::Null);
        }
        if let Some(id) = &self.tool_call_id {
            value["tool_call_id"] = Value::String(id.clone());
        }
        value
    }

    pub fn tool(tool_call_id: String, content: String) -> Self {
        Self {
            role: "tool".into(),
            content: Some(content),
            tool_calls: None,
            tool_call_id: Some(tool_call_id),
            images: None,
        }
    }
}

fn is_empty_assistant(message: &Message) -> bool {
    message.role == "assistant"
        && message
            .content
            .as_deref()
            .map_or(true, |content| content.trim().is_empty())
        && message.tool_calls.as_ref().map_or(true, Vec::is_empty)
        && message.images.as_ref().map_or(true, Vec::is_empty)
}

fn wire_messages(messages: &[Message]) -> Vec<Value> {
    messages
        .iter()
        .filter(|message| !is_empty_assistant(message))
        .map(Message::to_wire)
        .collect()
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct PromptTokensDetails {
    #[serde(default)]
    pub cached_tokens: u64,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub prompt_tokens_details: Option<PromptTokensDetails>,
    /// DeepSeek reports the cache split at the top level of `usage`. Kept as an
    /// Option so an absent field can be told apart from a genuine zero hit.
    #[serde(default)]
    pub prompt_cache_hit_tokens: Option<u64>,
    #[serde(default)]
    pub prompt_cache_miss_tokens: Option<u64>,
}

impl Usage {
    /// Prompt tokens the provider served from its cache.
    ///
    /// DeepSeek reports `prompt_cache_hit_tokens`; OpenAI-compatible routes
    /// report the same quantity as `prompt_tokens_details.cached_tokens`. Read
    /// whichever is present so the hit rate is real on every route.
    pub fn cache_hit_tokens(&self) -> u64 {
        if let Some(hit) = self.prompt_cache_hit_tokens {
            return hit;
        }
        self.prompt_tokens_details
            .as_ref()
            .map(|details| details.cached_tokens)
            .unwrap_or(0)
    }

    /// Prompt tokens the provider billed uncached.
    pub fn cache_miss_tokens(&self) -> u64 {
        if let Some(miss) = self.prompt_cache_miss_tokens {
            return miss;
        }
        self.prompt_tokens.saturating_sub(self.cache_hit_tokens())
    }

    /// Cache hit rate: hit / (hit + miss). Zero when the prompt is empty.
    pub fn cache_hit_rate(&self) -> f64 {
        let hit = self.cache_hit_tokens();
        let total = hit + self.cache_miss_tokens();
        if total == 0 {
            0.0
        } else {
            hit as f64 / total as f64
        }
    }
}

#[derive(Debug, Default)]
pub struct Turn {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    pub usage: Option<Usage>,
}

#[derive(Default, Clone)]
struct CallAccumulator {
    id: String,
    name: String,
    arguments: String,
}

fn accumulate_tool_calls(calls: &mut Vec<CallAccumulator>, items: &[Value]) {
    for item in items {
        let index = item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        while calls.len() <= index {
            calls.push(CallAccumulator::default());
        }
        let call = &mut calls[index];
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            if !id.is_empty() {
                call.id = id.to_string();
            }
        }
        if let Some(function) = item.get("function") {
            if let Some(name) = function.get("name").and_then(Value::as_str) {
                if !name.is_empty() {
                    call.name = name.to_string();
                }
            }
            if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                call.arguments.push_str(arguments);
            }
        }
    }
}

fn finish_tool_calls(calls: Vec<CallAccumulator>) -> Vec<ToolCall> {
    calls
        .into_iter()
        .enumerate()
        .filter(|(_, call)| !call.name.is_empty())
        .map(|(index, call)| ToolCall {
            id: if call.id.is_empty() {
                format!("call_{index}")
            } else {
                call.id
            },
            kind: "function".to_string(),
            function: FunctionCall {
                name: call.name,
                arguments: normalize_tool_arguments(&call.arguments),
            },
        })
        .collect()
}

pub struct Client {
    http: reqwest::Client,
    endpoint: String,
    model: String,
    api_key: Option<String>,
    remote: bool,
}

static SHARED_HTTP: OnceLock<reqwest::Client> = OnceLock::new();
static RATE_GATES: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

async fn wait_for_rate_gate(url: &str) {
    loop {
        let wait = {
            let gates = RATE_GATES.get_or_init(|| Mutex::new(HashMap::new()));
            let gates = gates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            gates
                .get(url)
                .map(|until| until.saturating_duration_since(Instant::now()))
                .unwrap_or_default()
        };
        if wait.is_zero() {
            return;
        }
        tokio::time::sleep(wait.min(Duration::from_secs(30))).await;
    }
}

fn set_rate_gate(url: &str, delay: Duration) {
    let gates = RATE_GATES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut gates = gates
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let until = Instant::now() + delay.min(Duration::from_secs(120));
    let entry = gates.entry(url.to_string()).or_insert(until);
    if until > *entry {
        *entry = until;
    }
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .map(Duration::from_secs)
}

fn shared_http() -> Result<reqwest::Client> {
    if let Some(client) = SHARED_HTTP.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .pool_idle_timeout(std::time::Duration::from_secs(90))
        .tcp_keepalive(std::time::Duration::from_secs(60))
        .build()
        .context("building HTTP client")?;
    let _ = SHARED_HTTP.set(client.clone());
    Ok(client)
}

/// Levels the local llama.cpp chat templates accept. OpenAI spells the "no
/// effort" level `none`, llama.cpp templates spell it `off`, and the Qwen
/// templates accept only `low`, `high` and `xhigh`.
fn local_reasoning_effort(effort: &str) -> &str {
    match effort {
        "off" | "none" => "off",
        "minimal" => "low",
        "medium" => "high",
        "max" => "xhigh",
        other => other,
    }
}

/// Reasoning is on when the caller asked for thinking or named a real effort
/// level. A local template rejects a real effort while thinking is disabled,
/// so the effort wins: asking for `high` means think.
fn local_thinking(think: bool, effort: Option<&str>) -> bool {
    think || matches!(effort, Some(level) if !matches!(level, "off" | "none"))
}

impl Client {
    pub fn new(endpoint: &str, model: &str, api_key: Option<&str>, remote: bool) -> Result<Self> {
        let http = shared_http()?;
        Ok(Self {
            http,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            model: model.to_string(),
            api_key: api_key.map(ToString::to_string),
            remote,
        })
    }

    fn chat_url(&self) -> String {
        if self.endpoint.ends_with("/v1") || self.endpoint.ends_with("/openai") {
            format!("{}/chat/completions", self.endpoint)
        } else {
            format!("{}/v1/chat/completions", self.endpoint)
        }
    }

    pub async fn count_tokens(&self, messages: &[Message], tools: &[Value]) -> Result<usize> {
        if self.remote {
            bail!("exact token counting is unavailable for remote providers");
        }
        let root = self.endpoint.trim_end_matches('/').trim_end_matches("/v1");
        let url = format!("{root}/tokenize");
        let content =
            serde_json::to_string(&json!({ "messages": wire_messages(messages), "tools": tools }))
                .context("serializing prompt for tokenize")?;
        let response = self
            .http
            .post(&url)
            .json(&json!({ "content": content }))
            .send()
            .await
            .with_context(|| format!("POST {url}"))?;
        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            bail!("tokenize returned {status}: {}", truncate(&text, 500));
        }
        let value: Value = response.json().await.context("parsing tokenize response")?;
        if let Some(tokens) = value.get("tokens").and_then(Value::as_array) {
            return Ok(tokens.len());
        }
        if let Some(count) = value.get("count").and_then(Value::as_u64) {
            return Ok(count as usize);
        }
        bail!("tokenize response had no token count");
    }

    pub async fn complete(
        &self,
        messages: &[Message],
        tools: &[Value],
        max_tokens: u32,
        temperature: f32,
        think: bool,
        effort: Option<&str>,
        cancel: Option<&Arc<AtomicBool>>,
        forced_tool: Option<&str>,
        on_delta: &mut (dyn FnMut(bool, &str) + Send),
    ) -> Result<Turn> {
        if is_cancelled(cancel) {
            bail!("cancelled");
        }
        let mut body = json!({
            "model": self.model,
            "messages": wire_messages(messages),
            "max_tokens": max_tokens,
            "temperature": temperature,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        if !self.remote {
            body["chat_template_kwargs"] =
                json!({ "enable_thinking": local_thinking(think, effort) });
        }
        if let Some(effort) = effort {
            let effort = if self.remote {
                if effort == "off" {
                    "none"
                } else {
                    effort
                }
            } else {
                local_reasoning_effort(effort)
            };
            body["reasoning_effort"] = json!(effort);
        }
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
            body["tool_choice"] = match forced_tool {
                Some(name) => json!({ "type": "function", "function": { "name": name } }),
                None => json!("auto"),
            };
        }

        let url = self.chat_url();
        let mut rate_limit_retries = 0usize;
        let response = loop {
            wait_for_rate_gate(&url).await;
            let mut request = self.http.post(&url).json(&body);
            if let Some(key) = &self.api_key {
                if !key.is_empty() {
                    request = request.bearer_auth(key);
                }
            }
            let response = request
                .send()
                .await
                .with_context(|| format!("POST {url}"))?;
            if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
                if rate_limit_retries >= 8 {
                    let text = response.text().await.unwrap_or_default();
                    bail!(
                        "model server returned 429 Too Many Requests: {}",
                        truncate(&text, 2000)
                    );
                }
                let delay = retry_after(&response).unwrap_or_else(|| Duration::from_secs(20));
                set_rate_gate(&url, delay);
                rate_limit_retries += 1;
                continue;
            }
            break response;
        };

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            bail!("model server returned {status}: {}", truncate(&text, 2000));
        }

        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let mut turn = Turn::default();
        let mut calls: Vec<CallAccumulator> = Vec::new();

        while let Some(chunk) = stream.next().await {
            if is_cancelled(cancel) {
                bail!("cancelled");
            }
            let chunk = chunk.context("reading stream chunk")?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));

            while let Some(newline) = buffer.find('\n') {
                let line: String = buffer.drain(..=newline).collect();
                let line = line.trim();
                if line.is_empty() || line.starts_with(':') {
                    continue;
                }
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    continue;
                }
                let value: Value = match serde_json::from_str(data) {
                    Ok(value) => value,
                    Err(_) => continue,
                };

                if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
                    if let Ok(parsed) = serde_json::from_value::<Usage>(usage.clone()) {
                        turn.usage = Some(parsed);
                    }
                }

                let Some(choice) = value.get("choices").and_then(|choices| choices.get(0)) else {
                    continue;
                };
                if let Some(delta) = choice.get("delta") {
                    if let Some(text) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .and_then(Value::as_str)
                    {
                        if !text.is_empty() {
                            on_delta(true, text);
                        }
                    }
                    if let Some(text) = delta.get("content").and_then(Value::as_str) {
                        if !text.is_empty() {
                            turn.content.push_str(text);
                            on_delta(false, text);
                        }
                    }
                    if let Some(items) = delta.get("tool_calls").and_then(Value::as_array) {
                        accumulate_tool_calls(&mut calls, items);
                    }
                }
                if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                    if !reason.is_empty() {
                        turn.finish_reason = Some(reason.to_string());
                    }
                }
            }
        }

        turn.tool_calls = finish_tool_calls(calls);

        Ok(turn)
    }
}

/// Maximum characters of unusable argument text kept for the error message.
const MAX_INVALID_ARGUMENT_CHARS: usize = 2000;

/// Key used to carry argument text that could not be turned into an object.
/// `tools::execute` reports it instead of a misleading missing-argument error.
pub const INVALID_ARGUMENTS_KEY: &str = "__invalid_arguments";

/// Return the model's argument text as a JSON object string.
///
/// Small local models routinely wrap the object in a code fence, add prose, or
/// leave a trailing comma. Discarding that text turns "the JSON was malformed"
/// into "you forgot `command`" and invites a blind retry, so repair what is
/// recoverable and carry the rest in `INVALID_ARGUMENTS_KEY`.
fn normalize_tool_arguments(arguments: &str) -> String {
    let arguments = arguments.trim();
    if arguments.is_empty() {
        return "{}".to_string();
    }
    if let Some(object) = parse_object(arguments) {
        return object;
    }
    if let Some(object) = repair_tool_arguments(arguments) {
        return object;
    }
    let kept: String = arguments.chars().take(MAX_INVALID_ARGUMENT_CHARS).collect();
    serde_json::json!({ INVALID_ARGUMENTS_KEY: kept }).to_string()
}

fn parse_object(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.is_object().then(|| text.to_string())
}

fn repair_tool_arguments(arguments: &str) -> Option<String> {
    let stripped = strip_code_fence(arguments);
    let mut candidates = vec![stripped.clone()];
    candidates.extend(balanced_objects(&stripped));
    for candidate in candidates {
        let variants = [
            candidate.clone(),
            remove_trailing_commas(&candidate),
            escape_controls_in_strings(&candidate),
            remove_trailing_commas(&escape_controls_in_strings(&candidate)),
        ];
        for variant in variants {
            if let Some(object) = parse_object(&variant) {
                return Some(object);
            }
        }
    }
    None
}

/// Escape raw control characters that a model left inside a string literal,
/// which is how multi-line `write_file` content usually arrives.
fn escape_controls_in_strings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if in_string {
            if escaped {
                escaped = false;
                out.push(ch);
                continue;
            }
            match ch {
                '\\' => {
                    escaped = true;
                    out.push(ch);
                }
                '"' => {
                    in_string = false;
                    out.push(ch);
                }
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                other => out.push(other),
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
        }
        out.push(ch);
    }
    out
}

fn strip_code_fence(text: &str) -> String {
    let Some(rest) = text.strip_prefix("```") else {
        return text.to_string();
    };
    let body = rest.split_once('\n').map(|(_, tail)| tail).unwrap_or(rest);
    body.trim_end()
        .strip_suffix("```")
        .unwrap_or(body)
        .trim()
        .to_string()
}

/// Collect every balanced `{...}` run, ignoring braces inside string literals.
fn balanced_objects(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut objects = Vec::new();
    let mut start = None;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in chars.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    start = Some(index);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    if let Some(from) = start.take() {
                        objects.push(chars[from..=index].iter().collect());
                    }
                }
            }
            _ => {}
        }
    }
    objects
}

/// Drop commas that directly precede `}` or `]`, ignoring string literals.
fn remove_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in chars.iter().enumerate() {
        out.push(*ch);
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            ',' => {
                let next = chars[index + 1..].iter().find(|c| !c.is_whitespace());
                if matches!(next, Some('}') | Some(']')) {
                    out.pop();
                }
            }
            _ => {}
        }
    }
    out
}

/// Placeholder tool result used when a run stopped before a call finished.
pub const MISSING_TOOL_RESULT: &str = "tool result missing: the run stopped before this call finished (the app was closed, the run was cancelled, or it crashed). Re-run the tool if you still need the result.";

/// Make `messages` valid for an OpenAI-compatible chat API.
///
/// The API requires one tool message per `tool_call_id` after every assistant
/// `tool_calls` message, and rejects tool messages that match no call. A run
/// interrupted mid-tool — app closed, process killed, cancelled — writes exactly
/// that shape, and from then on every request fails with `400 ... insufficient
/// tool messages following tool_calls`, including the first one after resuming.
/// Repairing here fixes such a session on load instead of forcing a new chat.
pub fn repair_tool_pairs(messages: &mut Vec<Message>) -> usize {
    let mut repairs = 0usize;
    let mut out: Vec<Message> = Vec::with_capacity(messages.len() + 4);
    let mut index = 0usize;
    while index < messages.len() {
        let message = messages[index].clone();
        if message.role == "tool" {
            // Its call is gone: truncated, compacted away, or never written.
            repairs += 1;
            index += 1;
            continue;
        }
        let calls = message.tool_calls.clone().unwrap_or_default();
        out.push(message);
        index += 1;
        if calls.is_empty() {
            continue;
        }
        let mut pending: Vec<String> = calls.iter().map(|call| call.id.clone()).collect();
        while index < messages.len() && messages[index].role == "tool" {
            let tool = messages[index].clone();
            let id = tool.tool_call_id.clone().unwrap_or_default();
            if let Some(position) = pending.iter().position(|call| *call == id) {
                pending.remove(position);
                out.push(tool);
            } else {
                // Duplicate or unattached result.
                repairs += 1;
            }
            index += 1;
        }
        for id in pending {
            out.push(Message::tool(id, MISSING_TOOL_RESULT.to_string()));
            repairs += 1;
        }
    }
    if repairs > 0 {
        *messages = out;
    }
    repairs
}

fn is_cancelled(cancel: Option<&Arc<AtomicBool>>) -> bool {
    cancel
        .map(|flag| flag.load(Ordering::SeqCst))
        .unwrap_or(false)
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push_str("...");
    out
}

#[cfg(test)]
mod effort_tests {
    use super::*;

    #[test]
    fn maps_effort_levels_to_what_the_local_template_accepts() {
        assert_eq!(local_reasoning_effort("off"), "off");
        assert_eq!(local_reasoning_effort("none"), "off");
        assert_eq!(local_reasoning_effort("minimal"), "low");
        assert_eq!(local_reasoning_effort("medium"), "high");
        assert_eq!(local_reasoning_effort("max"), "xhigh");
        assert_eq!(local_reasoning_effort("high"), "high");
        assert_eq!(local_reasoning_effort("xhigh"), "xhigh");
    }

    #[test]
    fn a_real_effort_turns_thinking_on() {
        assert!(local_thinking(false, Some("high")));
        assert!(local_thinking(false, Some("max")));
        assert!(local_thinking(false, Some("low")));
        assert!(!local_thinking(false, Some("off")));
        assert!(!local_thinking(false, Some("none")));
        assert!(!local_thinking(false, None));
        assert!(local_thinking(true, None));
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    fn parse(body: &str) -> Usage {
        serde_json::from_str(body).expect("usage should decode")
    }

    #[test]
    fn reads_the_deepseek_cache_split() {
        let usage = parse(
            r#"{"prompt_tokens":1000,"completion_tokens":40,
                "prompt_cache_hit_tokens":900,"prompt_cache_miss_tokens":100}"#,
        );
        assert_eq!(usage.cache_hit_tokens(), 900);
        assert_eq!(usage.cache_miss_tokens(), 100);
        assert!((usage.cache_hit_rate() - 0.9).abs() < f64::EPSILON);
    }

    #[test]
    fn falls_back_to_openai_details_when_the_deepseek_fields_are_absent() {
        let usage = parse(
            r#"{"prompt_tokens":1000,"completion_tokens":40,
                "prompt_tokens_details":{"cached_tokens":250}}"#,
        );
        assert_eq!(usage.cache_hit_tokens(), 250);
        // No explicit miss count, so derive it from the prompt total.
        assert_eq!(usage.cache_miss_tokens(), 750);
        assert!((usage.cache_hit_rate() - 0.25).abs() < f64::EPSILON);
    }

    #[test]
    fn reports_zero_rate_when_the_provider_says_nothing_about_caching() {
        let usage = parse(r#"{"prompt_tokens":0,"completion_tokens":0}"#);
        assert_eq!(usage.cache_hit_tokens(), 0);
        assert_eq!(usage.cache_miss_tokens(), 0);
        assert_eq!(usage.cache_hit_rate(), 0.0);
    }

    #[test]
    fn a_reported_zero_hit_is_not_mistaken_for_a_missing_field() {
        let usage = parse(
            r#"{"prompt_tokens":500,"completion_tokens":10,
                "prompt_cache_hit_tokens":0,"prompt_cache_miss_tokens":500}"#,
        );
        assert_eq!(usage.cache_hit_tokens(), 0);
        assert_eq!(usage.cache_miss_tokens(), 500);
        assert_eq!(usage.cache_hit_rate(), 0.0);
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    fn replay(raw: &str, name: &str, arguments: Value) {
        let deltas: Vec<Value> = serde_json::from_str(raw).expect("fixture is JSON");
        let mut calls = Vec::new();
        for delta in deltas {
            if let Some(items) = delta.get("tool_calls").and_then(Value::as_array) {
                accumulate_tool_calls(&mut calls, items);
            }
        }
        let calls = finish_tool_calls(calls);
        assert_eq!(calls.len(), 1, "fixture should contain one call");
        assert_eq!(calls[0].function.name, name);
        let parsed: Value = serde_json::from_str(&calls[0].function.arguments)
            .expect("normalized arguments must be JSON");
        assert_eq!(parsed, arguments);
    }

    #[test]
    fn replays_a_fragmented_llama_cpp_tool_call() {
        replay(
            include_str!("../tests/fixtures/tool_calls/llama_cpp_qwen4.json"),
            "read_file",
            serde_json::json!({"path": "README.md"}),
        );
    }

    #[test]
    fn replays_a_strata_tool_call() {
        replay(
            include_str!("../tests/fixtures/tool_calls/strata_qwen4.json"),
            "grep",
            serde_json::json!({"pattern": "tool-call"}),
        );
    }
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    fn invalid_text(repaired: &str) -> String {
        let value: serde_json::Value =
            serde_json::from_str(repaired).expect("normalized arguments must stay valid JSON");
        value
            .get(INVALID_ARGUMENTS_KEY)
            .and_then(serde_json::Value::as_str)
            .expect("unusable text should be carried in the reserved key")
            .to_string()
    }

    #[test]
    fn keeps_a_valid_object_as_is() {
        assert_eq!(
            normalize_tool_arguments(r#"{"command":"ls -la"}"#),
            r#"{"command":"ls -la"}"#
        );
    }

    #[test]
    fn empty_arguments_stay_an_empty_object() {
        assert_eq!(normalize_tool_arguments("   "), "{}");
    }

    #[test]
    fn strips_a_markdown_code_fence() {
        assert_eq!(
            normalize_tool_arguments("```json\n{\"command\": \"ls\"}\n```"),
            r#"{"command": "ls"}"#
        );
    }

    #[test]
    fn recovers_an_object_surrounded_by_prose() {
        assert_eq!(
            normalize_tool_arguments("Running this:\n{\"command\": \"df -h\"}\nDone."),
            r#"{"command": "df -h"}"#
        );
    }

    #[test]
    fn drops_a_trailing_comma() {
        assert_eq!(
            normalize_tool_arguments(r#"{"command": "ls",}"#),
            r#"{"command": "ls"}"#
        );
    }

    #[test]
    fn carries_unparseable_text_instead_of_dropping_it() {
        let repaired = normalize_tool_arguments(r#"{"command": "ls -la"#);
        assert!(invalid_text(&repaired).contains("ls -la"));
    }

    #[test]
    fn rejects_json_that_is_not_an_object() {
        assert!(invalid_text(&normalize_tool_arguments("[1,2,3]")).contains("[1,2,3]"));
    }

    #[test]
    fn escapes_raw_newlines_inside_strings() {
        let repaired =
            normalize_tool_arguments("{\"path\": \"a.txt\", \"content\": \"line one\nline two\"}");
        assert_eq!(
            repaired,
            r#"{"path": "a.txt", "content": "line one\nline two"}"#
        );
    }

    #[test]
    fn keeps_braces_inside_strings_balanced() {
        assert_eq!(
            normalize_tool_arguments("{\"command\": \"echo '}'\"}"),
            "{\"command\": \"echo '}'\"}"
        );
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn call(id: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: FunctionCall {
                name: "bash".into(),
                arguments: "{}".into(),
            },
        }
    }

    fn assistant_with(ids: &[&str]) -> Message {
        Message::assistant("working".into(), ids.iter().map(|id| call(id)).collect())
    }

    #[test]
    fn leaves_a_complete_exchange_alone() {
        let mut messages = vec![
            Message::system("s"),
            assistant_with(&["a"]),
            Message::tool("a".into(), "result".into()),
            Message::user("next"),
        ];
        let before = messages.len();
        assert_eq!(repair_tool_pairs(&mut messages), 0);
        assert_eq!(messages.len(), before);
        assert_eq!(messages[2].content.as_deref(), Some("result"));
    }

    #[test]
    fn fills_in_a_missing_result() {
        let mut messages = vec![
            assistant_with(&["a"]),
            Message::tool("a".into(), "ok".into()),
            Message::user("hi"),
        ];
        assert_eq!(repair_tool_pairs(&mut messages), 0);

        let mut broken = vec![assistant_with(&["a"]), Message::user("hi")];
        assert_eq!(repair_tool_pairs(&mut broken), 1);
        assert_eq!(broken[1].role, "tool");
        assert_eq!(broken[1].tool_call_id.as_deref(), Some("a"));
        assert!(broken[1]
            .content
            .as_deref()
            .unwrap()
            .contains("tool result missing"));
    }

    #[test]
    fn drops_results_whose_call_is_gone() {
        let mut messages = vec![
            Message::tool("ghost".into(), "orphan".into()),
            Message::user("hi"),
        ];
        assert_eq!(repair_tool_pairs(&mut messages), 1);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, "user");
    }

    #[test]
    fn orders_multiple_results_and_keeps_them_attached() {
        let mut messages = vec![
            assistant_with(&["a", "b"]),
            Message::tool("b".into(), "second".into()),
        ];
        assert_eq!(repair_tool_pairs(&mut messages), 1);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].tool_call_id.as_deref(), Some("b"));
        assert_eq!(messages[2].tool_call_id.as_deref(), Some("a"));
    }
}
