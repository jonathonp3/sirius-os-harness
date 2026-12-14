//! MCP client with stdio and Streamable HTTP transports.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Deserialize)]
pub struct McpConfig {
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub call_name: String,
    pub description: String,
    pub input_schema: Value,
}

pub struct McpServer {
    pub name: String,
    pub tools: Vec<McpTool>,
    /// Kept so the transport can be started on first use.
    config: McpServerConfig,
    /// Empty until the server is actually needed. Tool schemas come from the
    /// on-disk cache at startup, so a server costs nothing until it is called.
    transport: tokio::sync::OnceCell<Transport>,
}

#[derive(Default)]
pub struct McpLoad {
    pub servers: Vec<Arc<McpServer>>,
    pub failures: Vec<McpFailure>,
}

pub struct McpFailure {
    pub name: String,
    pub error: String,
}

/// Send a request on an already-connected transport.
///
/// This deliberately does not touch the `OnceCell`, so `connect` can use it
/// while it is still building the cell.
async fn send_on(
    transport: &Transport,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value> {
    match transport {
        Transport::Stdio(transport) => transport.request(method, params, timeout).await,
        Transport::Http(transport) => transport.request(method, params, timeout).await,
    }
}

async fn notify_on(transport: &Transport, method: &str, params: Value) -> Result<()> {
    match transport {
        Transport::Stdio(transport) => transport.notify(method, params).await,
        Transport::Http(transport) => transport.notify(method, params).await,
    }
}

impl McpServer {
    /// The transport this server is *configured* to use.
    ///
    /// This is deliberately independent of whether the process has been
    /// spawned yet. Servers start lazily on first tool call, so reporting
    /// runtime state here made every idle server display as "not started"
    /// in the settings panel even though it was fully configured and usable.
    pub fn transport_name(&self) -> &'static str {
        if self.config.url.is_some() {
            "http"
        } else {
            "stdio"
        }
    }

    /// Whether the transport has actually been started.
    ///
    /// Only for diagnostics; the UI shows [`Self::transport_name`] because
    /// lazy servers are usable without being started.
    pub fn is_running(&self) -> bool {
        self.transport.get().is_some()
    }

    /// Configured, callable state for the settings panel.
    ///
    /// `"running"` means the process or HTTP client is live. `"idle"` means the
    /// server is configured and its tool schemas are known, but nothing has
    /// spawned yet because no tool has been called. `"idle"` is healthy, not an
    /// error: it is the normal state after startup.
    pub fn state(&self) -> &'static str {
        if self.is_running() {
            "running"
        } else {
            "idle"
        }
    }

    /// Actively probe the server: start it if needed and re-list its tools.
    ///
    /// This is what the settings panel's Verify button calls. Chat never calls
    /// it, so an idle server still costs nothing until a tool is actually used.
    pub async fn verify(&self) -> Result<Vec<String>> {
        let transport = self.ensure_started().await?;
        let listed = send_on(transport, "tools/list", json!({}), Duration::from_secs(20))
            .await
            .with_context(|| format!("listing tools for MCP server `{}`", self.name))?;
        let tools = parse_tools(&listed, &self.name);
        if let Err(error) = cache::write_tools(&self.name, &tools) {
            eprintln!(
                "MCP server `{}` tool cache not written: {error:#}",
                self.name
            );
        }
        Ok(tools.into_iter().map(|tool| tool.call_name).collect())
    }

    /// Start the server if it is not running yet.
    ///
    /// The tool schemas are known from the cache, so nothing needs the process
    /// until a tool is actually called. Starting here keeps the cost off the
    /// startup path.
    async fn ensure_started(&self) -> Result<&Transport> {
        self.transport
            .get_or_try_init(|| async {
                let started = McpServer::connect(self.config.clone()).await?;
                started
                    .transport
                    .into_inner()
                    .context("MCP transport missing after connect")
            })
            .await
    }
}

enum Transport {
    Stdio(StdioTransport),
    Http(HttpTransport),
}

struct StdioTransport {
    stdin: Mutex<tokio::process::ChildStdin>,
    pending: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>>,
    next_id: AtomicU64,
    #[allow(dead_code)]
    child: Mutex<tokio::process::Child>,
}

struct HttpTransport {
    http: reqwest::Client,
    url: String,
    session: Mutex<Option<String>>,
    next_id: AtomicU64,
}

pub async fn load(path: &Path) -> Result<McpLoad> {
    let text = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("reading MCP config {}", path.display()))?;
    let config: McpConfig = serde_json::from_str(&text)
        .with_context(|| format!("parsing MCP config {}", path.display()))?;

    let mut servers = Vec::new();
    let mut failures = Vec::new();
    let mut call_names = HashSet::new();
    // MCP servers are independent of plugins and skills. A server listed in
    // mcp.json is always started, so it is discoverable and callable even when
    // the plugin that ships it is disabled, or when no plugin ships it at all.
    // Disabling a plugin hides that plugin's skill text and plugin tools; it
    // does not remove the MCP server.
    for server in config.servers {
        match (&server.command, &server.url) {
            (Some(_), Some(_)) => bail!(
                "MCP server `{}` sets both `command` and `url`; choose one",
                server.name
            ),
            (None, None) => bail!(
                "MCP server `{}` needs either `command` (stdio) or `url` (HTTP)",
                server.name
            ),
            _ => {}
        }
        // Tool schemas are cached so a server can be advertised without being
        // spawned. Only a cold cache forces a spawn at startup.
        let cached = cache::read(&server).unwrap_or_default();
        let started = match McpServer::lazy(server.clone(), cached).await {
            Ok(started) => Arc::new(started),
            Err(error) => {
                eprintln!("MCP server `{}` unavailable: {error:#}", server.name);
                failures.push(McpFailure {
                    name: server.name.clone(),
                    error: format!("{error:#}"),
                });
                continue;
            }
        };
        if let Err(error) = cache::write(&started) {
            eprintln!(
                "MCP server `{}` tool cache not written: {error:#}",
                started.name
            );
        }
        for tool in &started.tools {
            if !call_names.insert(tool.call_name.clone()) {
                bail!("duplicate MCP tool name `{}`", tool.call_name);
            }
        }
        servers.push(started);
    }
    Ok(McpLoad { servers, failures })
}

impl McpServer {
    /// Spawn the process (or open the HTTP client) and complete the MCP
    /// handshake, returning the live transport and the advertised tools.
    async fn connect(config: McpServerConfig) -> Result<Self> {
        let transport = if let Some(url) = config.url.clone() {
            if url.starts_with("https://") {
                bail!(
                    "MCP HTTP server `{}` uses https, but this build has no TLS",
                    config.name
                );
            }
            Transport::Http(HttpTransport {
                http: reqwest::Client::builder()
                    .build()
                    .context("building MCP HTTP client")?,
                url,
                session: Mutex::new(None),
                next_id: AtomicU64::new(1),
            })
        } else {
            Transport::Stdio(StdioTransport::start(&config).await?)
        };

        let mut server = Self {
            name: config.name.clone(),
            tools: Vec::new(),
            config,
            transport: tokio::sync::OnceCell::new_with(Some(transport)),
        };
        let transport = server.transport.get().context("transport not set")?;
        send_on(
            transport,
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "sirius-harness", "version": env!("CARGO_PKG_VERSION") }
            }),
            Duration::from_secs(20),
        )
        .await
        .with_context(|| format!("initializing MCP server `{}`", server.name))?;
        notify_on(transport, "notifications/initialized", json!({})).await?;

        let listed = send_on(transport, "tools/list", json!({}), Duration::from_secs(20)).await?;
        server.tools = parse_tools(&listed, &server.name);
        Ok(server)
    }

    /// Build a server handle without spawning anything.
    ///
    /// `tools` normally comes from the on-disk cache; when it is empty the
    /// server is spawned once at startup so the schemas can be discovered and
    /// cached for next time.
    async fn lazy(config: McpServerConfig, tools: Vec<McpTool>) -> Result<Self> {
        let server = Self {
            name: config.name.clone(),
            tools,
            config,
            transport: tokio::sync::OnceCell::new(),
        };
        if server.tools.is_empty() {
            // No cache yet: pay the spawn once to learn the tool list.
            let started = McpServer::connect(server.config.clone()).await?;
            let tools = started.tools.clone();
            return Ok(Self {
                name: started.name,
                tools,
                config: started.config,
                transport: tokio::sync::OnceCell::new_with(Some(
                    started
                        .transport
                        .into_inner()
                        .context("transport vanished")?,
                )),
            });
        }
        Ok(server)
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        send_on(self.ensure_started().await?, method, params, timeout).await
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        notify_on(self.ensure_started().await?, method, params).await
    }

    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<String> {
        let result = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                Duration::from_secs(60),
            )
            .await?;

        let mut text = String::new();
        if let Some(items) = result.get("content").and_then(Value::as_array) {
            for item in items {
                if let Some(part) = item.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(part);
                }
            }
        }
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            bail!("MCP tool error: {text}");
        }
        if text.is_empty() {
            text = serde_json::to_string(&result).unwrap_or_default();
        }
        Ok(text)
    }
}

impl StdioTransport {
    async fn start(config: &McpServerConfig) -> Result<Self> {
        let command = config.command.as_deref().context("missing MCP command")?;
        let mut process = Command::new(command);
        process
            .args(&config.args)
            .envs(&config.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = process
            .spawn()
            .with_context(|| format!("spawning `{command}`"))?;
        let stdin = child.stdin.take().context("MCP stdin unavailable")?;
        let stdout = child.stdout.take().context("MCP stdout unavailable")?;

        let pending: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let reader_pending = pending.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let Some(id) = value.get("id").and_then(Value::as_u64) else {
                    continue;
                };
                if let Some(sender) = reader_pending.lock().await.remove(&id) {
                    let _ = sender.send(value);
                }
            }
        });

        Ok(Self {
            stdin: Mutex::new(stdin),
            pending,
            next_id: AtomicU64::new(1),
            child: Mutex::new(child),
        })
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.pending.lock().await.insert(id, sender);
        self.write_line(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await?;

        let response = tokio::time::timeout(timeout, receiver)
            .await
            .with_context(|| format!("MCP `{method}` timed out"))?
            .context("MCP server closed")?;
        if let Some(error) = response.get("error") {
            bail!("MCP `{method}` failed: {error}");
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write_line(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }

    async fn write_line(&self, message: &Value) -> Result<()> {
        let mut line = serde_json::to_string(message).context("encoding MCP request")?;
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }
}

impl HttpTransport {
    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let response = tokio::time::timeout(timeout, self.send(&body, Some(id)))
            .await
            .with_context(|| format!("MCP HTTP `{method}` timed out"))??;
        let response = response.context("MCP HTTP returned no response")?;
        if let Some(error) = response.get("error") {
            bail!("MCP `{method}` failed: {error}");
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.send(&body, None).await?;
        Ok(())
    }

    async fn send(&self, body: &Value, expect_id: Option<u64>) -> Result<Option<Value>> {
        let mut request = self
            .http
            .post(&self.url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .json(body);
        if let Some(session) = self.session.lock().await.clone() {
            request = request.header("Mcp-Session-Id", session);
        }

        let response = request.send().await.context("POSTing to MCP HTTP server")?;
        let status = response.status();
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
        {
            *self.session.lock().await = Some(session.to_string());
        }
        if status.as_u16() == 202 {
            return Ok(None);
        }
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            bail!("MCP HTTP {status}: {text}");
        }

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = response
            .bytes()
            .await
            .context("reading MCP HTTP response")?;

        if content_type.contains("text/event-stream") {
            let value = parse_sse(&bytes, expect_id)?;
            Ok(Some(value))
        } else {
            let value: Value =
                serde_json::from_slice(&bytes).context("MCP HTTP response is not JSON")?;
            Ok(Some(value))
        }
    }
}

fn parse_tools(listed: &Value, server_name: &str) -> Vec<McpTool> {
    listed
        .get("tools")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|tool| {
                    let name = tool.get("name")?.as_str()?.to_string();
                    let description = tool
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("MCP tool")
                        .to_string();
                    let input_schema = tool
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                    Some(McpTool {
                        call_name: format!("mcp__{}__{}", sanitize(server_name), sanitize(&name)),
                        name,
                        description,
                        input_schema,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_sse(bytes: &[u8], expect_id: Option<u64>) -> Result<Value> {
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        match expect_id {
            Some(id) if value.get("id").and_then(Value::as_u64) != Some(id) => continue,
            _ => return Ok(value),
        }
    }
    bail!("MCP SSE response did not contain the expected result")
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

/// On-disk cache of each server's tool schemas.
///
/// Starting every MCP server at boot costs a process per server and a
/// handshake on the startup path. The tool list rarely changes, so it is
/// cached and a server is only spawned when one of its tools is called.
mod cache {
    use super::{McpServer, McpTool};
    use crate::paths;
    use anyhow::{Context, Result};
    use std::path::PathBuf;

    fn dir() -> PathBuf {
        paths::data_root().join("mcp-tools")
    }

    fn sanitize(name: &str) -> String {
        name.chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    }

    fn path_for(name: &str) -> PathBuf {
        dir().join(format!("{}.json", sanitize(name)))
    }

    pub fn read(server: &super::McpServerConfig) -> Result<Vec<McpTool>> {
        let path = path_for(&server.name);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let tools: Vec<McpTool> =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        Ok(tools)
    }

    pub fn write(server: &McpServer) -> Result<()> {
        write_tools(&server.name, &server.tools)
    }

    pub fn write_tools(name: &str, tools: &[McpTool]) -> Result<()> {
        if tools.is_empty() {
            return Ok(());
        }
        let path = path_for(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(tools)?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}
