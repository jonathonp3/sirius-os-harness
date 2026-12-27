//! HTTP + SSE host. The browser client consumes the same agent loop as the CLI.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE}};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use chrono::Local;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Semaphore, mpsc, oneshot};
use tokio_stream::wrappers::UnboundedReceiverStream;

use harness_engine::agent::{self, EventSink};
use harness_engine::tools::{PermissionEffect, PermissionRule, ToolPolicy};
use harness_protocol::SseEvent;
use harness_engine::approval::{self, ApprovalRequest, Approver};
use harness_engine::bundles::{self, Bundle};
use harness_engine::automations::{self, AutomationTask};
use harness_engine::feedback::{self, FeedbackEntry};
use harness_engine::session::{self, Session};
use harness_engine::llm::Message;
use harness_engine::providers;
use harness_engine::registry;
use harness_engine::permissions;
use harness_engine::workspaces;

mod memory_profile;
use memory_profile::MemoryProfileManager;

#[derive(Clone)]
pub struct UiAssets {
    pub index: String,
    pub assets: std::collections::HashMap<String, Vec<u8>>,
}

impl UiAssets {
    pub fn empty() -> Self {
        Self { index: String::new(), assets: std::collections::HashMap::new() }
    }

    pub async fn load(dir: impl AsRef<std::path::Path>) -> Result<Self> {
        let dir = dir.as_ref();
        let index = tokio::fs::read_to_string(dir.join("index.html"))
            .await
            .with_context(|| format!("reading {}", dir.join("index.html").display()))?;
        let mut assets = std::collections::HashMap::new();
        let mut entries = tokio::fs::read_dir(dir.join("assets")).await?;
        while let Some(entry) = entries.next_entry().await? {
            if entry.file_type().await?.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                assets.insert(name, tokio::fs::read(entry.path()).await?);
            }
        }
        Ok(Self { index, assets })
    }
}

struct AppState {
    config: agent::Config,
    data_dir: PathBuf,
    token: String,
    http: reqwest::Client,
    slots: Semaphore,
    concurrency: usize,
    queued: AtomicUsize,
    pending_approvals: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    auto_approve: bool,
    session_lock: Arc<Mutex<()>>,
    active_sessions: Arc<StdMutex<HashSet<String>>>,
    memory_profile: Arc<MemoryProfileManager>,
    undoing: Arc<StdMutex<HashSet<String>>>,
    mcp_failures: Arc<Vec<harness_engine::mcp::McpFailure>>,
    automations: Arc<Mutex<Vec<AutomationTask>>>,
    document_progress: Arc<StdMutex<HashMap<String, harness_engine::documents::IndexProgress>>>,
    bundles: Arc<Vec<Bundle>>,
    ui: UiAssets,
}

fn running_provider(config: &agent::Config) -> &'static str {
    if !config.remote {
        return "local";
    }
    if config.endpoint.contains("deepseek") {
        "deepseek"
    } else if config.endpoint.contains("moonshot") || config.endpoint.contains("kimi") {
        "kimi"
    } else {
        "remote"
    }
}

pub async fn run(
    config: agent::Config,
    data_dir: PathBuf,
    port: u16,
    token: Option<String>,
    open: bool,
    concurrency: usize,
    auto_approve: bool,
    mcp_failures: Arc<Vec<harness_engine::mcp::McpFailure>>,
    ui: UiAssets,
) -> Result<()> {
    let token = match token {
        Some(token) => token,
        None => random_token()?,
    };
    let automation_path = data_dir.join("automations.json");
    let automation_tasks = automations::load(&automation_path).await.unwrap_or_default();
    let state = Arc::new(AppState {
        config,
        data_dir,
        token: token.clone(),
        http: reqwest::Client::new(),
        slots: Semaphore::new(concurrency),
        concurrency,
        queued: AtomicUsize::new(0),
        pending_approvals: Arc::new(Mutex::new(HashMap::new())),
        auto_approve,
        session_lock: Arc::new(Mutex::new(())),
        active_sessions: Arc::new(StdMutex::new(HashSet::new())),
        memory_profile: Arc::new(MemoryProfileManager::default()),
        undoing: Arc::new(StdMutex::new(HashSet::new())),
        mcp_failures,
        automations: Arc::new(Mutex::new(automation_tasks)),
        document_progress: Arc::new(StdMutex::new(HashMap::new())),
        bundles: Arc::new(bundles::load()),
        ui,
    });
    tokio::spawn(automation_loop(state.clone()));
    tokio::spawn(apply_remote_runtime_policy(state.clone()));
    let app = Router::new()
        .route("/", get(index))
        .route("/assets/{file}", get(asset))
        .route("/api/health", get(health))
        .route("/api/models", get(models))
        .route("/api/providers", get(providers_status))
        .route("/api/remote-providers", post(set_remote_providers))
        .route("/api/providers/test", post(test_provider))
        .route("/api/remote-runtime", post(set_remote_runtime))
        .route("/api/profiles", get(profiles_status).post(select_profile))
        .route("/api/provider-manager", get(list_managed_providers).post(save_managed_provider))
        .route("/api/provider-manager/{id}", delete(delete_managed_provider))
        .route("/api/provider-manager/order", post(reorder_managed_providers))
        .route("/api/provider-manager/discover", post(discover_managed_models))
        .route("/api/providers/select", post(select_provider))
        .route("/api/providers/restart", post(restart_provider))
        .route("/api/local-models", get(local_models))
        .route("/api/local-models/details", get(local_model_details))
        .route("/api/local-models/tags", post(set_local_model_tags))
        .route("/api/local-models/select", post(select_local_model))
        .route("/api/local-models/rename", post(rename_local_model))
        .route("/api/local-models/delete", post(delete_local_model))
        .route("/api/local-runtime", get(local_runtime))
        .route("/api/local-runtime/doctor", get(local_runtime_doctor))
        .route("/api/local-runtime/{action}", post(local_runtime_action))
        .route("/api/memory-profile/sync", post(sync_memory_profile))
        .route("/api/performance", get(performance_history))
        .route("/api/performance/bench", post(performance_bench))
        .route("/api/model-compare", post(model_compare))
        .route("/api/model-catalog/curated", get(model_catalog_curated))
        .route("/api/model-catalog/search", get(model_catalog_search))
        .route("/api/model-catalog/files", get(model_catalog_files))
        .route("/api/model-catalog/install", post(model_catalog_install))
        .route("/api/model-catalog/status", get(model_catalog_status))
        .route("/api/model-catalog/cancel", post(model_catalog_cancel))
        .route("/api/mcp/status", get(mcp_status))
        .route("/api/mcp/verify", post(mcp_verify))
        .route("/api/skills", get(list_skills))
        .route("/api/plugins", get(list_plugins))
        .route("/api/bundles", get(list_bundles))
        .route("/api/bundle/{id}/{file}", get(bundle_asset))
        .route("/api/automations", get(list_automations).post(create_automation))
        .route("/api/automations/{id}", axum::routing::delete(delete_automation).patch(update_automation))
        .route("/api/artifact", get(artifact))
        .route("/api/sessions", get(list_sessions))
        .route("/api/sessions/search", get(search_sessions))
        .route("/api/sessions/export", get(export_sessions))
        .route("/api/sessions/{id}/export", get(export_session))
        .route("/api/sessions/{id}/branch", post(branch_session))
        .route("/api/sync", get(sync_status))
        .route("/api/sync/config", post(sync_save_config))
        .route("/api/sync/hosted/config", post(sync_save_hosted_config))
        .route("/api/sync/run", post(sync_run))
        .route("/api/sync/import", post(sync_import))
        .route(
            "/api/sync/accounts",
            get(list_sync_accounts).post(create_sync_account),
        )
        .route("/api/sync/accounts/{id}", delete(delete_sync_account))
        .route("/api/sync/hosted/list", get(hosted_sync_list))
        .route(
            "/api/sync/hosted/session",
            put(hosted_sync_put).layer(DefaultBodyLimit::max(40 * 1024 * 1024)),
        )
        .route(
            "/api/sync/hosted/session/{owner_id}/{session_id}",
            get(hosted_sync_get),
        )
        .route("/api/feedback", post(submit_feedback))
        .route("/api/workspaces", get(list_workspaces).post(create_workspace))
        .route("/api/workspaces/{id}", delete(delete_workspace))
        .route("/api/workspaces/{id}/files", get(workspace_files).post(workspace_create_entry))
        .route("/api/workspaces/{id}/file", get(workspace_file).put(workspace_write_file).delete(workspace_delete_entry))
        .route("/api/workspaces/{id}/raw", get(workspace_raw))
        .route("/api/workspaces/{id}/upload", post(workspace_upload).layer(DefaultBodyLimit::max(25 * 1024 * 1024)))
        .route("/api/workspaces/{id}/rename", post(workspace_rename_entry))
        .route(
            "/api/sessions/{id}",
            get(get_session).patch(patch_session).delete(delete_session),
        )
        .route("/api/chat", post(chat).layer(DefaultBodyLimit::max(40 * 1024 * 1024)))
        .route("/api/mode", get(mode_get).post(mode_set))
        .route("/api/permission-profile", get(permission_get).post(permission_set))
        .route("/api/prompt-permissions", get(prompt_permissions_get).post(prompt_permissions_set))
        .route("/api/git-repositories", get(git_repositories_get).post(git_repositories_set))
        .route("/api/memory", get(memory_list))
        .route("/api/memory/pin", post(memory_pin))
        .route("/api/memory/{id}", delete(memory_forget))
        .route("/api/documents", get(documents_list))
        .route(
            "/api/documents/sources",
            post(documents_add_source).delete(documents_remove_source),
        )
        .route("/api/documents/reindex", post(documents_reindex))
        .route("/api/documents/search", get(documents_search))
        .route("/api/documents/progress", get(documents_progress))
        .route(
            "/api/prompt-templates",
            get(prompt_templates).post(save_prompt_template),
        )
        .route("/api/prompt-templates/{id}", delete(delete_prompt_template))
        .route(
            "/api/workflow-presets",
            get(workflow_presets).post(save_workflow_preset),
        )
        .route("/api/workflow-presets/{id}", delete(delete_workflow_preset))
        .route("/api/undo", post(undo))
        .route("/api/orchestrator/plans", get(orchestrator_plans))
        .route("/api/orchestrator/tasks", get(orchestrator_tasks))
        .route("/api/orchestrator/tasks/{id}/terminate", post(orchestrator_terminate))
        .route("/api/orchestrator/plans/{id}/complete", post(orchestrator_complete))
        .route("/api/approval", post(approval))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .context("binding 127.0.0.1")?;
    let address = listener.local_addr()?;
    println!("harness serve listening on http://{address}/?token={token}");
    if open {
        let url = format!("http://{address}/?token={token}");
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }
    axum::serve(listener, app).await.context("serving HTTP")?;
    Ok(())
}

async fn index(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
) -> Response {
    let token = query.token.unwrap_or_default();
    let mut styles = String::new();
    let mut scripts = String::new();
    for bundle in state.bundles.iter() {
        for style in &bundle.manifest.styles {
            styles.push_str(&format!(
                "<link rel=\"stylesheet\" href=\"/api/bundle/{}/{}\">",
                bundle.id, style
            ));
        }
        scripts.push_str(&format!(
            "<script src=\"/api/bundle/{}/{}?token={}\"></script>",
            bundle.id, bundle.manifest.entry, token
        ));
    }
    let html = state
        .ui
        .index
        .replace("</head>", &format!("{styles}</head>"))
        .replace("</body>", &format!("{scripts}</body>"));
    Html(html).into_response()
}

async fn list_bundles(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let bundles = state
        .bundles
        .iter()
        .map(|bundle| {
            json!({
                "id": bundle.id,
                "name": bundle.manifest.name,
                "version": bundle.manifest.version,
                "description": bundle.manifest.description,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({ "bundles": bundles })).into_response()
}

async fn bundle_asset(
    State(state): State<Arc<AppState>>,
    Path((id, file)): Path<(String, String)>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let Some(bundle) = state.bundles.iter().find(|bundle| bundle.id == id) else {
        return (StatusCode::NOT_FOUND, "bundle not found").into_response();
    };
    let path = match bundles::asset(bundle, &file) {
        Ok(path) => path,
        Err(_) => return (StatusCode::NOT_FOUND, "bundle asset not found").into_response(),
    };
    let content_type = match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mut response = bytes.into_response();
            response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
            response
        }
        Err(_) => (StatusCode::NOT_FOUND, "bundle asset not found").into_response(),
    }
}

async fn asset(
    State(state): State<Arc<AppState>>,
    Path(file): Path<String>,
) -> Response {
    let Some(content) = state.ui.assets.get(&file) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let content_type = match std::path::Path::new(&file).extension().and_then(|value| value.to_str()).unwrap_or_default() {
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json; charset=utf-8",
        "aff" | "dic" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    let mut response = content.clone().into_response();
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("public, max-age=3600"),
    );
    response
}

async fn health() -> Response {
    Json(json!({
        "status": "ok",
        "capabilities": {
            "max_tokens_cap": 65536,
            "token_budget_aliases": [
                "max_tokens",
                "max_completion_tokens",
                "max_output_tokens"
            ],
            "timings": true,
            "sse_keepalive_seconds": 10,
            "modes": ["chat", "orchestrator"],
            "not_implemented": [
                "response_format.json_schema",
                "constrained_decoding"
            ]
        }
    }))
    .into_response()
}

async fn models(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let url = format!("{}/v1/models", state.config.endpoint.trim_end_matches('/'));
    match state.http.get(&url).send().await {
        Ok(response) => {
            let status = response.status();
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                return (StatusCode::BAD_GATEWAY, text).into_response();
            }
            match response.json::<serde_json::Value>().await {
                Ok(value) => Json(value).into_response(),
                Err(error) => {
                    (StatusCode::BAD_GATEWAY, format!("invalid model list: {error}")).into_response()
                }
            }
        }
        Err(error) => {
            (StatusCode::BAD_GATEWAY, format!("model server unreachable: {error}")).into_response()
        }
    }
}

async fn mcp_status(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let servers: Vec<Value> = state
        .config
        .mcp
        .iter()
        .map(|server| {
            json!({
                "name": server.name,
                "transport": server.transport_name(),
                "running": server.is_running(),
                "state": server.state(),
                "tools": server.tools.iter().map(|tool| json!({
                    "name": tool.name,
                    "call_name": tool.call_name,
                    "description": tool.description,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let failures: Vec<Value> = state
        .mcp_failures
        .iter()
        .map(|failure| json!({ "name": failure.name, "error": failure.error }))
        .collect();
    Json(json!({
        "servers": servers,
        "failures": failures,
        "tool_count": state.config.mcp.iter().map(|server| server.tools.len()).sum::<usize>(),
    }))
    .into_response()
}

/// Actively start one MCP server and re-list its tools.
///
/// This is an explicit user action from the settings panel. Chat never calls
/// it: servers stay lazy so an idle server costs no process.
async fn mcp_verify(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<McpVerifyBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let Some(server) = state
        .config
        .mcp
        .iter()
        .find(|server| server.name == body.name)
    else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("unknown MCP server `{}`", body.name) }))).into_response();
    };
    match server.verify().await {
        Ok(tools) => Json(json!({
            "name": server.name,
            "state": server.state(),
            "running": server.is_running(),
            "tools": tools,
            "tool_count": tools.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "name": server.name, "state": server.state(), "error": format!("{error:#}") })),
        )
            .into_response(),
    }
}

async fn modelctl(args: &[&str]) -> Result<String> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    let helper = format!("{home}/.local/bin/sirius-harness-modelctl");
    let mut command = tokio::process::Command::new(&helper);
    command.args(args);
    let output = tokio::time::timeout(Duration::from_secs(300), command.output())
        .await
        .context("model helper timed out")?
        .context("running model helper")?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        bail!("{}", if stderr.is_empty() { stdout } else { stderr });
    }
    Ok(stdout)
}

fn model_tags_path(state: &AppState) -> PathBuf {
    state.data_dir.join("model-tags.json")
}

fn read_model_tags(state: &AppState) -> HashMap<String, Vec<String>> {
    std::fs::read_to_string(model_tags_path(state))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_model_tags(state: &AppState, tags: &HashMap<String, Vec<String>>) -> Result<()> {
    let path = model_tags_path(state);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(tags)?)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

fn hide_local_provider() -> bool {
    std::env::var("HARNESS_HIDE_LOCAL_PROVIDER")
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn hide_remote_providers() -> bool {
    if harness_engine::providers::remote_opt_in() {
        return false;
    }
    std::env::var("HARNESS_HIDE_REMOTE_PROVIDERS")
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn remote_providers_disabled() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": "remote providers are disabled; enable them in Settings" })),
    )
        .into_response()
}

fn profile_file() -> Option<PathBuf> {
    std::env::var_os("HARNESS_PROFILE_FILE").map(PathBuf::from)
}

fn profile_registry_path() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("HARNESS_REGISTRY") {
        return Ok(PathBuf::from(path));
    }
    registry::default_path()
}

fn current_profile_name(default: Option<&String>) -> String {
    if let Ok(name) = std::env::var("HARNESS_PROFILE") {
        return name;
    }
    if let Some(path) = profile_file() {
        if let Ok(name) = std::fs::read_to_string(path) {
            let name = name.trim();
            if !name.is_empty() {
                return name.to_string();
            }
        }
    }
    default.cloned().unwrap_or_else(|| "local".to_string())
}

#[derive(Deserialize)]
struct ManagedModelBody {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    context_window: Option<usize>,
    #[serde(default)]
    max_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct ManagedProviderBody {
    id: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    base_url: String,
    #[serde(default = "default_managed_api")]
    api: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    models: Vec<ManagedModelBody>,
}

fn default_managed_api() -> String { "openai-completions".to_string() }

async fn list_managed_providers(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) { return unauthorized(); }
    if hide_remote_providers() { return remote_providers_disabled(); }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    match harness_engine::provider_manager::list(&path) {
        Ok(providers) => Json(json!({ "providers": providers })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct DiscoverBody {
    base_url: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

#[derive(Deserialize)]
struct OrderProviderBody {
    id: String,
    #[serde(default)]
    models: Vec<String>,
}

#[derive(Deserialize)]
struct OrderBody {
    providers: Vec<OrderProviderBody>,
}

async fn reorder_managed_providers(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<OrderBody>,
) -> Response {
    if !authorized(&state, &query, &headers) { return unauthorized(); }
    if hide_remote_providers() { return remote_providers_disabled(); }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let providers: Vec<(String, Vec<String>)> = body.providers.into_iter().map(|item| (item.id, item.models)).collect();
    match harness_engine::provider_manager::set_order(&path, &providers) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn discover_managed_models(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<DiscoverBody>,
) -> Response {
    if !authorized(&state, &query, &headers) { return unauthorized(); }
    if hide_remote_providers() { return remote_providers_disabled(); }
    let key = body.key.as_deref().filter(|value| !value.trim().is_empty())
        .map(str::to_string)
        .or_else(|| body.provider.as_deref().and_then(harness_engine::provider_manager::keychain_get));
    match harness_engine::provider_manager::discover(&body.base_url, key.as_deref()).await {
        Ok(models) => Json(json!({ "models": models })).into_response(),
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn save_managed_provider(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ManagedProviderBody>,
) -> Response {
    if !authorized(&state, &query, &headers) { return unauthorized(); }
    if hide_remote_providers() { return remote_providers_disabled(); }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let provider = harness_engine::provider_manager::ManagedProvider {
        id: body.id.clone(),
        display_name: if body.display_name.trim().is_empty() { body.id.clone() } else { body.display_name },
        base_url: body.base_url,
        api: body.api,
        api_key_env: String::new(),
        key_present: false,
        models: body.models.into_iter().map(|model| harness_engine::provider_manager::ManagedModel {
            id: model.id,
            name: model.name,
            context_window: model.context_window,
            max_tokens: model.max_tokens,
        }).collect(),
    };
    if let Err(error) = harness_engine::provider_manager::save(&path, &provider, body.key.as_deref()) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    match harness_engine::provider_manager::list(&path) {
        Ok(providers) => Json(json!({ "providers": providers })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn delete_managed_provider(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) { return unauthorized(); }
    if hide_remote_providers() { return remote_providers_disabled(); }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if let Err(error) = harness_engine::provider_manager::remove(&path, &id) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    Json(json!({ "ok": true })).into_response()
}

async fn profiles_status(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let loaded = match registry::load(&path) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => return Json(json!({ "profiles": [], "active": "local", "source": path })).into_response(),
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let active = current_profile_name(loaded.default.as_ref());
    let hide_remote = hide_remote_providers();
    let mut ordered: Vec<_> = loaded.models.iter().collect();
    if let Ok(path) = profile_registry_path() {
        ordered.sort_by_key(|(_, profile)| harness_engine::provider_manager::order_rank(&path, profile.provider.as_deref().unwrap_or(""), &profile.model));
    }
    let profiles: Vec<Value> = ordered.into_iter().filter(|(_, profile)| {
        !hide_remote || profile.provider.as_deref().map(|provider| provider == "local").unwrap_or(true)
    }).map(|(name, profile)| json!({
        "name": name,
        "model": profile.model,
        "provider": profile.provider,
        "think": profile.think.unwrap_or(false),
        "context_limit": profile.context_limit,
        "max_tokens": profile.max_tokens,
    })).collect();
    Json(json!({ "profiles": profiles, "active": active, "source": path })).into_response()
}

#[derive(Deserialize)]
struct ProfileSelectBody {
    name: String,
}

async fn select_profile(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ProfileSelectBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let path = match profile_registry_path() {
        Ok(path) => path,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let loaded = match registry::load(&path) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "no registry configured" }))).into_response(),
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if !loaded.models.contains_key(&body.name) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("unknown profile `{}`", body.name) }))).into_response();
    }
    if hide_remote_providers()
        && loaded
            .models
            .get(&body.name)
            .map(|profile| profile.provider.as_deref() != Some("local"))
            .unwrap_or(false)
    {
        return remote_providers_disabled();
    }
    if let Err(error) = state.memory_profile.clear_owned() {
        eprintln!("[memory-profile] could not clear profile before profile switch: {error}");
    }
    let Some(file) = profile_file() else {
        return (StatusCode::CONFLICT, Json(json!({ "error": "HARNESS_PROFILE_FILE is not configured" }))).into_response();
    };
    if let Some(parent) = file.parent() {
        if let Err(error) = tokio::fs::create_dir_all(parent).await {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
        }
    }
    if let Err(error) = tokio::fs::write(&file, format!("{}\n", body.name)).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    Json(json!({ "active": body.name, "restart_required": true, "message": "Profile saved. Restart Altair to apply it." })).into_response()
}

async fn providers_status(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let hide_remote = hide_remote_providers();
    let active = if hide_remote {
        "local".to_string()
    } else {
        providers::active().unwrap_or_else(|_| "local".to_string())
    };
    let current_provider = running_provider(&state.config);
    let current_model = if state.config.remote {
        state.config.model.clone()
    } else {
        modelctl(&["list"])
            .await
            .ok()
            .and_then(|output| serde_json::from_str::<Value>(&output).ok())
            .and_then(|value| value.get("active").and_then(Value::as_str).map(ToString::to_string))
            .unwrap_or_else(|| state.config.model.clone())
    };
    let list: Vec<Value> = providers::PROVIDERS
        .iter()
        .filter(|provider| (!hide_remote || provider.id == "local") && (!hide_local_provider() || provider.id != "local"))
        .map(|provider| {
            json!({
                "id": provider.id,
                "label": provider.label,
                "model": provider.model,
                "endpoint": provider.endpoint,
                "key_env": provider.key_env,
                "key_present": provider.id == "local" || providers::key_present(provider),
            })
        })
        .collect();
    Json(json!({
        "active": active,
        "current_provider": current_provider,
        "current_model": current_model,
        "current_endpoint": state.config.endpoint,
        "current_remote": state.config.remote,
        "restart_required": active != current_provider,
        "providers": list,
        "remote_hidden": hide_remote,
        "remote_opt_in": providers::remote_opt_in(),
        "stop_local_when_remote": providers::stop_local_when_remote(),
        "secrets_path": if hide_remote {
            String::new()
        } else {
            providers::secrets_path().map(|path| path.to_string_lossy().to_string()).unwrap_or_default()
        },
    }))
    .into_response()
}

#[derive(Deserialize)]
struct RemoteProvidersBody {
    enabled: bool,
}

async fn set_remote_providers(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<RemoteProvidersBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if let Err(error) = providers::set_remote_opt_in(body.enabled) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{error:#}") })),
        )
            .into_response();
    }
    if body.enabled {
        return Json(json!({
            "enabled": true,
            "restart_required": false,
        }))
        .into_response();
    }

    let active_before = providers::active().unwrap_or_default();
    let _ = providers::select("local");
    let mut profile_reset = false;
    if let (Some(file), Ok(path)) = (profile_file(), profile_registry_path()) {
        if let Ok(Some(loaded)) = registry::load(&path) {
            let current = current_profile_name(loaded.default.as_ref());
            let current_is_remote = loaded
                .models
                .get(&current)
                .map(|profile| profile.provider.as_deref() != Some("local"))
                .unwrap_or(false);
            if current_is_remote {
                if let Some((name, _)) = loaded
                    .models
                    .iter()
                    .find(|(_, profile)| profile.provider.as_deref() == Some("local"))
                {
                    if let Some(parent) = file.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if std::fs::write(&file, format!("{name}\n")).is_ok() {
                        profile_reset = true;
                    }
                }
            }
        }
    }
    let restart_required = state.config.remote || active_before != "local" || profile_reset;
    Json(json!({
        "enabled": false,
        "restart_required": restart_required,
        "message": if restart_required {
            "Remote providers disabled. Restart Lyra to return to the local-only provider."
        } else {
            "Remote providers disabled."
        },
    }))
    .into_response()
}

async fn apply_remote_runtime_policy(state: Arc<AppState>) {
    if !providers::stop_local_when_remote() {
        return;
    }
    let has_active_sessions = state
        .active_sessions
        .lock()
        .map(|sessions| !sessions.is_empty())
        .unwrap_or(true);
    if has_active_sessions {
        return;
    }
    let action = if state.config.remote { "stop" } else { "start" };
    if let Err(error) = modelctl(&[action]).await {
        eprintln!("[remote-runtime] could not {action} local llama-server: {error:#}");
    }
}

#[derive(Deserialize)]
struct RemoteRuntimeBody {
    stop_local_when_remote: bool,
}

async fn set_remote_runtime(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<RemoteRuntimeBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if let Err(error) = providers::set_stop_local_when_remote(body.stop_local_when_remote) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{error:#}") })),
        )
            .into_response();
    }
    if body.stop_local_when_remote {
        tokio::spawn(apply_remote_runtime_policy(state.clone()));
    } else {
        tokio::spawn(async {
            let _ = modelctl(&["start"]).await;
        });
    }
    Json(json!({
        "stop_local_when_remote": providers::stop_local_when_remote(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ProviderTestBody {
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

async fn test_provider(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ProviderTestBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if hide_remote_providers() {
        return remote_providers_disabled();
    }
    let explicit_key = body
        .key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string);
    let (endpoint, model, api_key, require_key, temperature) =
        if let Some(name) = body.profile.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            let path = match profile_registry_path() {
                Ok(path) => path,
                Err(error) => {
                    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
                }
            };
            let loaded = match registry::load(&path) {
                Ok(Some(loaded)) => loaded,
                Ok(None) => {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": "no registry configured" }))).into_response()
                }
                Err(error) => {
                    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
                }
            };
            let Some(profile) = loaded.models.get(name) else {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("unknown profile `{name}`") }))).into_response()
            };
            let spec = providers::profile_spec(profile);
            let endpoint = if spec.id == "local" {
                state.config.endpoint.clone()
            } else {
                profile.endpoint.clone().unwrap_or_else(|| spec.endpoint.to_string())
            };
            let model = profile.model.clone();
            let resolved_key = match explicit_key {
                Some(key) => Some(key),
                None => match providers::profile_api_key(profile) {
                    Ok(key) => key,
                    Err(error) => {
                        return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response()
                    }
                },
            };
            (
                endpoint,
                model,
                resolved_key,
                spec.key_env.is_some(),
                profile.temperature.unwrap_or_else(|| spec.temperature()),
            )
        } else {
            let provider_id = body
                .provider
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .unwrap_or("custom");
            let spec = providers::spec(provider_id).unwrap_or_else(|| {
                providers::spec("custom").expect("custom provider")
            });
            let endpoint = body
                .endpoint
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| spec.endpoint.to_string());
            let model = body
                .model
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| spec.model.to_string());
            let explicit_env = (provider_id == "custom").then_some("CUSTOM_API_KEY");
            let resolved_key = explicit_key
                .or_else(|| harness_engine::provider_manager::keychain_get(provider_id))
                .or_else(|| providers::api_key_with(&spec, explicit_env).ok().flatten());
            (
                endpoint,
                model,
                resolved_key,
                spec.key_env.is_some(),
                spec.temperature(),
            )
        };
    match providers::test_connection(&endpoint, &model, api_key.as_deref(), require_key, temperature).await {
        Ok(result) => Json(json!(result)).into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "endpoint": endpoint,
                "model": model,
                "key_present": api_key.is_some(),
                "error": format!("{error:#}"),
            })),
        )
            .into_response(),
    }
}

fn spawn_self_restart() -> std::io::Result<tokio::process::Child> {
    let exe = std::env::current_exe()?;
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut command = tokio::process::Command::new("sh");
    command
        .arg("-c")
        .arg("sleep 1; exec \"$0\" \"$@\"")
        .arg(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(false);
    command.spawn()
}

async fn restart_provider(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let unit = std::env::var("HARNESS_RESTART_UNIT")
        .unwrap_or_else(|_| "harness-desktop".to_string());
    if unit == "self" {
        return match spawn_self_restart() {
            Ok(_) => {
                tokio::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    std::process::exit(0);
                });
                Json(json!({
                    "restarting": true,
                    "message": "Restarting the application. The window will reconnect.",
                })).into_response()
            }
            Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("starting self restart: {error}") }))).into_response(),
        };
    }
    let mut command = tokio::process::Command::new("systemctl");
    command.args(["--user", "restart", &unit]);
    match command.spawn() {
        Ok(_) => Json(json!({
            "restarting": true,
            "message": "Restarting the application. The window will reconnect.",
        }))
        .into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("starting restart: {error}") }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct ProviderSelectBody {
    id: String,
}

async fn select_provider(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ProviderSelectBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if hide_remote_providers() && body.id != "local" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "remote providers are disabled for this app" }))).into_response();
    }
    if hide_local_provider() && body.id == "local" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "the local provider is disabled for this app" }))).into_response();
    }
    let active = state
        .active_sessions
        .lock()
        .map(|active| !active.is_empty())
        .unwrap_or(true);
    if active {
        return (StatusCode::CONFLICT, Json(json!({ "error": "a chat is running; stop it before switching providers" }))).into_response();
    }
    if let Err(error) = state.memory_profile.clear_owned() {
        eprintln!("[memory-profile] could not clear profile before provider switch: {error}");
    }
    match providers::select(&body.id) {
        Ok(()) => Json(json!({
            "active": body.id,
            "restart_required": true,
            "message": "Provider saved. Restart Local Harness to apply it.",
        }))
        .into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn local_models(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match modelctl(&["list"]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(mut value) => {
                let tags = read_model_tags(&state);
                value["chat_provider"] = json!(running_provider(&state.config));
                value["chat_remote"] = json!(state.config.remote);
                value["chat_model"] = json!(state.config.model);
                value["chat_endpoint"] = json!(state.config.endpoint);
                if let Some(models) = value.get_mut("models").and_then(Value::as_array_mut) {
                    for model in models {
                        let path = model.get("path").and_then(Value::as_str).unwrap_or_default();
                        let model_tags = tags.get(path).cloned().unwrap_or_default();
                        model["tags"] = json!(model_tags);
                    }
                }
                Json(value).into_response()
            }
            Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("invalid model helper output: {error}") }))).into_response(),
        },
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct LocalModelDetailsQuery {
    #[serde(default)]
    token: Option<String>,
    path: String,
}

async fn local_model_details(
    State(state): State<Arc<AppState>>,
    Query(query): Query<LocalModelDetailsQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token }, &headers) {
        return unauthorized();
    }
    match modelctl(&["details", &query.path]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("invalid model detail output: {error}") })),
            )
                .into_response(),
        },
        Err(error) => {
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

async fn local_runtime(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let status = match modelctl(&["status"]).await {
        Ok(output) => serde_json::from_str::<Value>(&output).unwrap_or(Value::Null),
        Err(error) => {
            return (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let selected = status.get("selected").cloned().unwrap_or(Value::Null);
    let active = status
        .get("active")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let healthy = status
        .get("healthy")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let selected_alias = selected
        .get("alias")
        .and_then(Value::as_str)
        .unwrap_or("");
    let health_path = local_data_home().join("sirius-harness/llama-health.jsonl");
    let tune_path = local_data_home().join("sirius-harness/llama-tune.jsonl");
    let mut quant = None;
    let mut n_ctx = None;
    let mut slots = None;
    if healthy {
        let url = format!("{}/props", state.config.endpoint.trim_end_matches('/'));
        if let Ok(response) = state.http.get(url).timeout(Duration::from_secs(2)).send().await {
            if let Ok(props) = response.json::<Value>().await {
                quant = props
                    .get("model_ftype")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                n_ctx = props
                    .pointer("/default_generation_settings/n_ctx")
                    .and_then(Value::as_u64);
                slots = props.get("total_slots").and_then(Value::as_u64);
            }
        }
    }
    if let Some(last) = last_json_line(&health_path) {
        let model = last.get("model").and_then(Value::as_str).unwrap_or("");
        if model == selected_alias || (!active.is_empty() && model == active) {
            if quant.is_none() {
                quant = last.get("quant").and_then(Value::as_str).map(ToString::to_string);
            }
            if n_ctx.is_none() {
                n_ctx = last.get("n_ctx").and_then(Value::as_u64);
            }
            if slots.is_none() {
                slots = last.get("slots").and_then(Value::as_u64);
            }
        }
    }
    if n_ctx.is_none() {
        n_ctx = selected.get("ctx_size").and_then(Value::as_u64);
    }
    if slots.is_none() {
        slots = selected.get("parallel").and_then(Value::as_u64);
    }
    let projector = selected
        .get("mmproj")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string);
    Json(json!({
        "selected": selected,
        "active": active,
        "healthy": healthy,
        "quant": quant,
        "n_ctx": n_ctx,
        "slots": slots,
        "vision": projector.is_some(),
        "projector": projector,
        "tune": last_json_line(&tune_path),
    }))
    .into_response()
}

async fn local_runtime_action(
    State(state): State<Arc<AppState>>,
    Path(action): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if action != "start" && action != "stop" && action != "restart" {
        return (StatusCode::BAD_REQUEST, "action must be start, stop, or restart").into_response();
    }
    let has_active_sessions = state
        .active_sessions
        .lock()
        .map(|sessions| !sessions.is_empty())
        .unwrap_or(true);
    if has_active_sessions {
        return (
            StatusCode::CONFLICT,
            "stop the running chat before changing the local model server",
        )
            .into_response();
    }
    let result = match action.as_str() {
        "start" => modelctl(&["start"]).await,
        "stop" => modelctl(&["stop"]).await,
        _ => modelctl(&["restart"]).await,
    };
    match result {
        Ok(output) => Json(json!({ "ok": true, "action": action, "output": output })).into_response(),
        Err(error) => {
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct MemoryProfileSyncBody {
    #[serde(default)]
    session: Option<String>,
}

/// Sync the temporary long-context profile with the chat currently displayed.
/// Lyra calls this when the active chat changes while the app is idle.
async fn sync_memory_profile(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<MemoryProfileSyncBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let active = state
        .active_sessions
        .lock()
        .map(|active| !active.is_empty())
        .unwrap_or(true);
    if active {
        return Json(json!({ "ok": true, "skipped": "a chat is running" })).into_response();
    }
    let manager = state.memory_profile.clone();
    let session = body.session.clone();
    match tokio::task::spawn_blocking(move || manager.sync_session(session.as_deref())).await {
        Ok(Ok(reset)) => Json(json!({ "ok": true, "reset": reset })).into_response(),
        Ok(Err(error)) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("memory profile reset failed: {error}") })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("memory profile reset task failed: {error}") })),
        )
            .into_response(),
    }
}

async fn performance_history(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match modelctl(&["history"]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("invalid performance history output: {error}") })),
            )
                .into_response(),
        },
        Err(error) => {
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct PerformanceBenchBody {
    #[serde(default)]
    tokens: Option<u32>,
}

async fn performance_bench(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<PerformanceBenchBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let busy = state
        .active_sessions
        .lock()
        .map(|sessions| !sessions.is_empty())
        .unwrap_or(true);
    if busy {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "stop the running chat before benchmarking the local model" })),
        )
            .into_response();
    }
    let tokens = body.tokens.unwrap_or(128).clamp(16, 1024).to_string();
    match modelctl(&["bench", "--tokens", &tokens, "--json"]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": format!("invalid benchmark output: {error}") })),
            )
                .into_response(),
        },
        Err(error) => {
            (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

#[derive(Deserialize)]
struct ModelCompareBody {
    left: String,
    right: String,
    prompt: String,
    #[serde(default)]
    max_tokens: Option<u32>,
}

async fn model_compare(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModelCompareBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let busy = state
        .active_sessions
        .lock()
        .map(|sessions| !sessions.is_empty())
        .unwrap_or(true);
    if busy {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "stop the running chat before comparing local models" })),
        )
            .into_response();
    }
    match harness_engine::compare::compare_models(
        &body.left,
        &body.right,
        &body.prompt,
        body.max_tokens,
    )
    .await
    {
        Ok(result) => Json(result).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn local_runtime_doctor(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match modelctl(&["doctor"]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => {
                (StatusCode::BAD_GATEWAY, Json(json!({"error": format!("invalid doctor output: {error}")}))).into_response()
            }
        },
        Err(error) => {
            (StatusCode::BAD_GATEWAY, Json(json!({"error": format!("{error:#}")}))).into_response()
        }
    }
}

fn local_data_home() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
}

fn last_json_line(path: &std::path::Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
}

#[derive(Deserialize)]
struct ModelTagsBody {
    path: String,
    tags: Vec<String>,
}

async fn set_local_model_tags(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModelTagsBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let path = body.path.trim();
    if !path.contains("/.local/share/llama.cpp/models/") || !std::path::Path::new(path).is_file() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unknown model path" }))).into_response();
    }
    let mut seen = HashSet::new();
    let mut clean = Vec::new();
    for raw in body.tags.iter().take(8) {
        let tag: String = raw.trim().chars().take(40).collect();
        if tag.is_empty() {
            continue;
        }
        let key = tag.to_lowercase();
        if seen.insert(key) {
            clean.push(tag);
        }
    }
    let mut tags = read_model_tags(&state);
    if clean.is_empty() {
        tags.remove(path);
    } else {
        tags.insert(path.to_string(), clean.clone());
    }
    if let Err(error) = write_model_tags(&state, &tags) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("saving tags: {error}") }))).into_response();
    }
    Json(json!({ "path": path, "tags": clean })).into_response()
}

#[derive(Deserialize)]
struct ModelRenameBody {
    path: String,
    name: String,
}

/// Resolve a path that must live inside the llama.cpp models directory.
///
/// This is a canonicalised prefix test rather than the substring check the tag
/// endpoint uses: `<models>/../.ssh/id_rsa` contains the models directory as a
/// substring but resolves outside it. Canonicalising first collapses `..` and
/// follows symlinks, so the prefix test is done on the real path.
fn resolve_model_path(raw: &str) -> Result<std::path::PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    resolve_model_path_in(std::path::Path::new(&home), raw)
}

/// The body of `resolve_model_path`, with the home directory passed in so it
/// can be tested without mutating the process environment.
fn resolve_model_path_in(home: &std::path::Path, raw: &str) -> Result<std::path::PathBuf> {
    let root = home.join(".local/share/llama.cpp/models");
    let root = root.canonicalize().context("resolving the models directory")?;
    let resolved = std::path::PathBuf::from(raw.trim())
        .canonicalize()
        .with_context(|| format!("resolving {raw}"))?;
    if resolved == root {
        bail!("that is the models directory, not a model");
    }
    if !resolved.starts_with(&root) {
        bail!("path is outside the models directory");
    }
    Ok(resolved)
}

/// Work out where a rename should land.
///
/// Only a bare name is accepted — no separators — so a rename can never move
/// the file out of its directory or turn it into a path. The extension is
/// preserved, because a `.gguf` that loses its extension stops being a model
/// as far as llama.cpp is concerned.
fn model_rename_target(source: &std::path::Path, name: &str) -> Result<std::path::PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        bail!("invalid name");
    }
    let parent = source.parent().ok_or_else(|| anyhow::anyhow!("model has no parent directory"))?;
    let extension = source.extension().map(|value| value.to_string_lossy().to_string()).unwrap_or_default();
    let file_name = if extension.is_empty() { name.to_string() } else { format!("{name}.{extension}") };
    Ok(parent.join(file_name))
}

async fn rename_local_model(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModelRenameBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let source = match resolve_model_path(&body.path) {
        Ok(path) => path,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let target = match model_rename_target(&source, &body.name) {
        Ok(target) => target,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if target == source {
        return Json(json!({ "ok": true, "path": source.display().to_string() })).into_response();
    }
    let file_name = target.file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_default();
    if target.exists() {
        return (StatusCode::CONFLICT, Json(json!({ "error": format!("{file_name} already exists") }))).into_response();
    }
    match tokio::fs::rename(&source, &target).await {
        Ok(()) => Json(json!({ "ok": true, "path": target.display().to_string(), "name": file_name })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error}") }))).into_response(),
    }
}

async fn delete_local_model(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModelSelectBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let path = match resolve_model_path(&body.path) {
        Ok(path) => path,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    // llama-server holds the active model open. Unlinking it would leave the
    // service pointing at a file that no longer exists.
    let active = std::path::Path::new(&state.config.model).canonicalize().ok();
    if active.as_deref() == Some(path.as_path()) {
        return (StatusCode::CONFLICT, Json(json!({ "error": "that model is active; switch to another model before deleting it" }))).into_response();
    }
    match tokio::fs::remove_file(&path).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct ModelSelectBody {
    path: String,
}

async fn select_local_model(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModelSelectBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let active = state
        .active_sessions
        .lock()
        .map(|active| !active.is_empty())
        .unwrap_or(true);
    if active {
        return (StatusCode::CONFLICT, Json(json!({ "error": "a chat is running; stop it before switching models" }))).into_response();
    }
    let manager = state.memory_profile.clone();
    match tokio::task::spawn_blocking(move || manager.reset()).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => eprintln!("[memory-profile] could not reset before model switch: {error}"),
        Err(error) => eprintln!("[memory-profile] model-switch reset task failed: {error}"),
    }
    match modelctl(&["select", &body.path]).await {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("invalid model helper output: {error}") }))).into_response(),
        },
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct CatalogQuery {
    query: Option<String>,
    repo: Option<String>,
}

#[derive(Deserialize)]
struct CatalogInstallBody {
    repo: String,
    file: String,
    #[serde(default)]
    mmproj: Option<String>,
}

fn catalog_response(result: Result<String>) -> Response {
    match result {
        Ok(output) => match serde_json::from_str::<Value>(&output) {
            Ok(value) => Json(value).into_response(),
            Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("invalid model helper output: {error}") }))).into_response(),
        },
        Err(error) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn model_catalog_curated(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match serde_json::from_str::<Value>(include_str!("model-catalog.json")) {
        Ok(value) => Json(value).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("invalid curated catalog: {error}") }))).into_response(),
    }
}

async fn model_catalog_search(
    State(state): State<Arc<AppState>>,
    Query(auth): Query<AuthQuery>,
    Query(catalog): Query<CatalogQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    let query = catalog.query.unwrap_or_default();
    if query.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "query is required" }))).into_response();
    }
    catalog_response(modelctl(&["search", query.trim()]).await)
}

async fn model_catalog_files(
    State(state): State<Arc<AppState>>,
    Query(auth): Query<AuthQuery>,
    Query(catalog): Query<CatalogQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    let repo = catalog.repo.unwrap_or_default();
    if repo.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "repo is required" }))).into_response();
    }
    catalog_response(modelctl(&["files", repo.trim()]).await)
}

async fn model_catalog_install(
    State(state): State<Arc<AppState>>,
    Query(auth): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<CatalogInstallBody>,
) -> Response {
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    catalog_response(modelctl(&["install", body.repo.trim(), body.file.trim()]).await)
}

async fn model_catalog_status(
    State(state): State<Arc<AppState>>,
    Query(auth): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    catalog_response(modelctl(&["download-status"]).await)
}

async fn model_catalog_cancel(
    State(state): State<Arc<AppState>>,
    Query(auth): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    catalog_response(modelctl(&["download-cancel"]).await)
}

async fn list_plugins(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let plugins = state
        .config
        .plugins
        .iter()
        .map(|plugin| json!({ "name": plugin.name, "description": plugin.description }))
        .collect::<Vec<_>>();
    Json(json!({ "plugins": plugins })).into_response()
}

async fn list_skills(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let skills = agent::load_skills(&state.config.workspace)
        .into_iter()
        .map(|(name, description)| json!({ "name": name, "description": description }))
        .collect::<Vec<_>>();
    Json(json!({ "skills": skills })).into_response()
}

async fn list_workspaces(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match workspaces::list(&state.data_dir, &state.config.workspace).await {
        Ok(items) => Json(json!({ "workspaces": items })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn create_workspace(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match workspaces::create(
        &state.data_dir,
        &state.config.workspace,
        &body.name,
        &body.path,
    )
    .await
    {
        Ok(workspace) => Json(json!({ "workspace": workspace })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct WorkspaceQuery {
    token: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

fn workspace_join(root: &std::path::Path, relative: &str) -> Result<std::path::PathBuf> {
    let candidate = root.join(relative);
    let canonical = candidate.canonicalize().with_context(|| format!("resolving {}", candidate.display()))?;
    let canonical_root = root.canonicalize().with_context(|| format!("resolving {}", root.display()))?;
    if !canonical.starts_with(&canonical_root) {
        anyhow::bail!("path escapes workspace");
    }
    Ok(canonical)
}

async fn workspace_root(state: &AppState, id: &str) -> Result<std::path::PathBuf> {
    let workspace = workspaces::get(&state.data_dir, &state.config.workspace, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("workspace not found"))?;
    Ok(std::path::PathBuf::from(workspace.path))
}

async fn workspace_files(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    let target = match workspace_join(&root, &relative) {
        Ok(path) => path,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let mut entries = Vec::new();
    let mut dir = match tokio::fs::read_dir(&target).await {
        Ok(dir) => dir,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    while let Ok(Some(entry)) = dir.next_entry().await {
        let metadata = match entry.metadata().await { Ok(metadata) => metadata, Err(_) => continue };
        let path = entry.path();
        let relative = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().to_string();
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "path": relative,
            "is_dir": metadata.is_dir(),
            "size": metadata.len(),
        }));
        if entries.len() >= 500 { break; }
    }
    entries.sort_by(|a, b| {
        let da = a.get("is_dir").and_then(Value::as_bool).unwrap_or(false);
        let db = b.get("is_dir").and_then(Value::as_bool).unwrap_or(false);
        db.cmp(&da).then_with(|| a.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase().cmp(&b.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase()))
    });
    Json(json!({ "path": relative, "entries": entries })).into_response()
}

#[derive(Deserialize)]
struct WorkspaceWriteBody {
    content: String,
}

#[derive(Deserialize)]
struct WorkspaceCreateBody {
    #[serde(default)]
    path: String,
    name: String,
    #[serde(default)]
    directory: bool,
}

async fn workspace_create_entry(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceCreateBody>,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    if body.name.trim().is_empty() || body.name.contains('/') || body.name == "." || body.name == ".." {
        return (StatusCode::BAD_REQUEST, "invalid name").into_response();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let parent = match workspace_join(&root, &body.path) {
        Ok(parent) => parent,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let target = parent.join(body.name.trim());
    if target.exists() {
        return (StatusCode::CONFLICT, "path already exists").into_response();
    }
    let result = if body.directory {
        tokio::fs::create_dir(&target).await
    } else {
        tokio::fs::write(&target, b"").await
    };
    match result {
        Ok(()) => Json(json!({ "path": target.strip_prefix(&root).unwrap_or(&target).to_string_lossy() })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct WorkspaceRenameBody {
    from: String,
    to: String,
}

async fn workspace_rename_entry(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceRenameBody>,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    if body.to.trim().is_empty() || body.to.contains('/') || body.to == "." || body.to == ".." {
        return (StatusCode::BAD_REQUEST, "invalid name").into_response();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let from = match workspace_join(&root, &body.from) {
        Ok(from) => from,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if from == root.canonicalize().unwrap_or_else(|_| root.clone()) {
        return (StatusCode::BAD_REQUEST, "cannot rename workspace root").into_response();
    }
    let parent = match from.parent() {
        Some(parent) => parent,
        None => return (StatusCode::BAD_REQUEST, "invalid source").into_response(),
    };
    let target = parent.join(body.to.trim());
    if target.exists() {
        return (StatusCode::CONFLICT, "path already exists").into_response();
    }
    match tokio::fs::rename(&from, &target).await {
        Ok(()) => Json(json!({ "path": target.strip_prefix(&root).unwrap_or(&target).to_string_lossy() })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn workspace_delete_entry(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    if relative.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "path is required").into_response();
    }
    let target = match workspace_join(&root, &relative) {
        Ok(target) => target,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let metadata = match tokio::fs::metadata(&target).await {
        Ok(metadata) => metadata,
        Err(_) => return (StatusCode::NOT_FOUND, "path not found").into_response(),
    };
    let result = if metadata.is_dir() { tokio::fs::remove_dir_all(&target).await } else { tokio::fs::remove_file(&target).await };
    match result {
        Ok(()) => Json(json!({ "deleted": relative })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn workspace_upload(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    if body.len() > 25 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "file is too large").into_response();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    if relative.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "path is required").into_response();
    }
    let requested = root.join(&relative);
    let parent = match requested.parent().unwrap_or(&root).canonicalize() {
        Ok(parent) => parent,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if !parent.starts_with(&root) {
        return (StatusCode::FORBIDDEN, "path escapes workspace").into_response();
    }
    match tokio::fs::write(&requested, &body).await {
        Ok(()) => Json(json!({ "path": relative, "bytes": body.len() })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn workspace_raw(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    let path = match workspace_join(&root, &relative) {
        Ok(path) => path,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return (StatusCode::NOT_FOUND, "file not found").into_response(),
    };
    if metadata.len() > 25 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "file is too large").into_response();
    }
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => return (StatusCode::NOT_FOUND, "file not found").into_response(),
    };
    let extension = path.extension().and_then(|value| value.to_str()).unwrap_or_default();
    let mime = artifact_mime(extension).unwrap_or("application/octet-stream");
    let mut response_headers = HeaderMap::new();
    response_headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    response_headers.insert(CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    response_headers.insert(
        axum::http::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    (response_headers, bytes).into_response()
}

async fn workspace_write_file(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceWriteBody>,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    if body.content.len() > 2 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "file is too large to write").into_response();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    if relative.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "path is required").into_response();
    }
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let requested = root.join(&relative);
    let parent = requested.parent().unwrap_or(&root);
    let parent = match parent.canonicalize() {
        Ok(parent) => parent,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    if !parent.starts_with(&root) {
        return (StatusCode::FORBIDDEN, "path escapes workspace").into_response();
    }
    if let Ok(existing) = requested.canonicalize() {
        if !existing.starts_with(&root) {
            return (StatusCode::FORBIDDEN, "path escapes workspace").into_response();
        }
    }
    if let Err(error) = tokio::fs::write(&requested, body.content.as_bytes()).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    Json(json!({ "path": relative, "bytes": body.content.len() })).into_response()
}

async fn workspace_file(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let root = match workspace_root(&state, &id).await {
        Ok(root) => root,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let relative = query.path.clone().unwrap_or_default();
    let path = match workspace_join(&root, &relative) {
        Ok(path) => path,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return (StatusCode::NOT_FOUND, "file not found").into_response(),
    };
    if metadata.len() > 2 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "file is too large to preview").into_response();
    }
    let content = match tokio::fs::read_to_string(&path).await {
        Ok(content) => content,
        Err(_) => return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "file is not text").into_response(),
    };
    Json(json!({ "path": relative, "content": content })).into_response()
}

async fn delete_workspace(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if id == "home" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "the Home workspace cannot be deleted" }))).into_response();
    }
    match workspaces::delete(&state.data_dir, &id).await {
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error": "workspace not found" }))).into_response(),
        Ok(true) => {
            let home = workspaces::home_workspace(&state.config.workspace);
            let mut moved = 0usize;
            if let Ok((sessions, _)) = session::list_sessions(&state.data_dir).await {
                for summary in sessions.iter().filter(|summary| summary.workspace == id) {
                    if let Ok(existing) = Session::open(&state.data_dir, &summary.id).await {
                        if existing
                            .append(json!({
                                "type": "workspace",
                                "id": home.id,
                                "name": home.name,
                                "path": home.path,
                            }))
                            .await
                            .is_ok()
                        {
                            moved += 1;
                        }
                    }
                }
            }
            Json(json!({ "deleted": true, "moved_sessions": moved })).into_response()
        }
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn export_parts(data_dir: &std::path::Path, session: &Session) -> Result<(session::SessionSummary, Vec<Message>)> {
    let index = session::SessionIndex::load(data_dir).await?;
    let summary = session.summary(data_dir, &index).await?;
    let messages = session.load_messages().await?;
    Ok((summary, messages))
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn export_markdown(summary: &session::SessionSummary, messages: &[Message]) -> String {
    let mut out = format!("# {}\n\n- ID: `{}`\n- Model: `{}`\n- Workspace: {} (`{}`)\n\n", summary.title, summary.id, summary.model, summary.workspace_name, summary.workspace);
    for message in messages {
        if message.role == "system" { continue; }
        let content = message.content.as_deref().unwrap_or("");
        let heading = match message.role.as_str() { "user" => "User", "assistant" => "Altair", "tool" => "Tool result", other => other };
        out.push_str(&format!("## {heading}\n\n{content}\n\n"));
        if let Some(calls) = &message.tool_calls {
            for call in calls {
                out.push_str(&format!("> Tool call: `{}` `{}`\n\n", call.function.name, call.function.arguments));
            }
        }
    }
    out
}

fn export_html(summary: &session::SessionSummary, messages: &[Message]) -> String {
    let mut body = String::new();
    for message in messages {
        if message.role == "system" { continue; }
        let content = message.content.as_deref().unwrap_or("");
        body.push_str(&format!("<article class=\"{}\" data-role=\"{}\"><p>{}</p>", html_escape(&message.role), html_escape(&message.role), html_escape(content).replace('\n', "<br>")));
        if let Some(calls) = &message.tool_calls {
            for call in calls {
                body.push_str(&format!("<details><summary>Tool call: {}</summary><pre>{}</pre></details>", html_escape(&call.function.name), html_escape(&call.function.arguments)));
            }
        }
        body.push_str("</article>");
    }
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:900px;margin:2rem auto;padding:0 1rem;color:#222}}article{{border-top:1px solid #ddd;padding:1rem 0}}pre{{white-space:pre-wrap;background:#f6f8fa;padding:.75rem}}[data-role=user]{{background:#f7f9fc}}[data-role=tool]{{font-family:monospace;font-size:14px}}</style></head><body><h1>{}</h1><p>{} · {}</p>{}</body></html>", html_escape(&summary.title), html_escape(&summary.title), html_escape(&summary.model), html_escape(&summary.workspace_name), body)
}

fn export_json(summary: &session::SessionSummary, messages: &[Message]) -> String {
    serde_json::to_string_pretty(&json!({ "session": summary, "messages": messages })).unwrap_or_else(|_| "{}".to_string())
}

fn export_formatted(format: &str, summary: &session::SessionSummary, messages: &[Message]) -> String {
    match format {
        "md" | "markdown" => export_markdown(summary, messages),
        "html" => export_html(summary, messages),
        "json" => export_json(summary, messages),
        _ => {
            let mut out = format!("=== {} ({}) ===\nModel: {}\nWorkspace: {} ({})\nCreated: {}\nUpdated: {}\n\n", summary.title, summary.id, summary.model, summary.workspace_name, summary.workspace, summary.created_at, summary.updated_at);
            for message in messages {
                if message.role == "system" { continue; }
                let content = message.content.as_deref().unwrap_or("");
                match message.role.as_str() {
                    "user" => out.push_str(&format!("--- user ---\n{content}\n\n")),
                    "assistant" => {
                        out.push_str(&format!("--- assistant ---\n{content}\n\n"));
                        if let Some(calls) = &message.tool_calls {
                            for call in calls { out.push_str(&format!("[tool call] {} {}\n", call.function.name, call.function.arguments)); }
                            out.push('\n');
                        }
                    }
                    "tool" => out.push_str(&format!("--- tool result ---\n{content}\n\n")),
                    other => out.push_str(&format!("--- {other} ---\n{content}\n\n")),
                }
            }
            out
        }
    }
}

fn formatted_download(text: String, filename: &str, format: &str) -> Response {
    let mime = match format { "html" => "text/html; charset=utf-8", "json" => "application/json; charset=utf-8", "md" | "markdown" => "text/markdown; charset=utf-8", _ => "text/plain; charset=utf-8" };
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) { headers.insert(CONTENT_DISPOSITION, value); }
    (headers, text).into_response()
}

fn text_download(text: String, filename: &str) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    let disposition = format!("attachment; filename=\"{filename}\"");
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    (headers, text).into_response()
}

async fn export_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<ExportQuery>,
    headers: HeaderMap,
) -> Response {
    let auth = AuthQuery { token: query.token.clone() };
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    let session = match Session::open(&state.data_dir, &id).await {
        Ok(session) => session,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let format = query.format.as_deref().unwrap_or("text");
    match export_parts(&state.data_dir, &session).await {
        Ok((summary, messages)) => {
            let text = export_formatted(format, &summary, &messages);
            let ext = match format { "html" => "html", "json" => "json", "md" | "markdown" => "md", _ => "txt" };
            formatted_download(text, &format!("altair-{}.{}", session.id, ext), format)
        }
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn export_sessions(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ExportQuery>,
    headers: HeaderMap,
) -> Response {
    let ExportQuery { token, workspace, ids, format } = query;
    let auth = AuthQuery { token };
    if !authorized(&state, &auth, &headers) {
        return unauthorized();
    }
    let (sessions, _) = match session::list_sessions(&state.data_dir).await {
        Ok(sessions) => sessions,
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    let selected: Option<Vec<String>> = ids.map(|ids| ids.split(',').map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect());
    let format = format.as_deref().unwrap_or("text");
    let mut parts = Vec::new();
    for summary in sessions {
        if let Some(workspace) = &workspace { if &summary.workspace != workspace { continue; } }
        if let Some(selected) = &selected { if !selected.iter().any(|id| id == &summary.id) { continue; } }
        let Ok(session) = Session::open(&state.data_dir, &summary.id).await else { continue };
        if let Ok((summary, messages)) = export_parts(&state.data_dir, &session).await {
            parts.push(export_formatted(format, &summary, &messages));
        }
    }
    let output = if parts.is_empty() {
        "No chats to export.\n".to_string()
    } else if format == "json" {
        format!("[{}]", parts.join(","))
    } else if format == "html" {
        format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>Altair export</title></head><body>{}</body></html>", parts.join("<hr>"))
    } else {
        parts.join("\n\n")
    };
    let ext = match format { "html" => "html", "json" => "json", "md" | "markdown" => "md", _ => "txt" };
    formatted_download(output, &format!("altair-chats.{ext}"), format)
}

#[derive(Deserialize)]
struct WorkspaceBody {
    name: String,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct ExportQuery {
    token: Option<String>,
    workspace: Option<String>,
    ids: Option<String>,
    format: Option<String>,
}

async fn list_sessions(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let _guard = state.session_lock.lock().await;
    match session::list_sessions(&state.data_dir).await {
        Ok((sessions, _)) => Json(json!({ "sessions": sessions })).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("{error:#}") })),
        )
            .into_response(),
    }
}

async fn sync_status(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let config = match harness_engine::sync::load_sync_config() {
        Ok(config) => config,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response()
        }
    };
    let (shared, shared_error) = match harness_engine::sync::list_shared_sessions().await {
        Ok(shared) => (shared, None),
        Err(error) => (Vec::new(), Some(format!("{error:#}"))),
    };
    Json(json!({ "config": config, "shared": shared, "shared_error": shared_error })).into_response()
}

#[derive(Deserialize)]
struct SyncConfigBody {
    folder: String,
    owner: String,
}

async fn sync_save_config(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<SyncConfigBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::sync::save_sync_config(&body.folder, &body.owner) {
        Ok(config) => Json(json!({ "config": config })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn sync_run(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let _guard = state.session_lock.lock().await;
    match harness_engine::sync::sync_now(&state.data_dir).await {
        Ok(report) => Json(json!({ "report": report })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

#[derive(Deserialize)]
struct SyncImportBody {
    owner_id: String,
    session_id: String,
}

async fn sync_import(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<SyncImportBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let _guard = state.session_lock.lock().await;
    match harness_engine::sync::import_shared_session(
        &state.data_dir,
        &body.owner_id,
        &body.session_id,
    )
    .await
    {
        Ok(session) => Json(json!({ "session": session })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

fn hosted_sync_root(state: &AppState) -> PathBuf {
    state.data_dir.join("sync-hosted")
}

fn hosted_request_token<'a>(token: Option<&'a str>, headers: &'a HeaderMap) -> Option<&'a str> {
    token.or_else(|| {
        headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
    })
}

fn hosted_account_for(
    state: &AppState,
    token: Option<&str>,
    headers: &HeaderMap,
) -> Result<Option<harness_engine::sync::HostedAccount>> {
    let Some(token) = hosted_request_token(token, headers) else {
        return Ok(None);
    };
    harness_engine::sync::authenticate_hosted_account(&hosted_sync_root(state), token)
}

#[derive(Deserialize)]
struct HostedSyncConfigBody {
    server_url: String,
    token: String,
}

async fn sync_save_hosted_config(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<HostedSyncConfigBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::sync::save_hosted_sync_config(&body.server_url, &body.token) {
        Ok(config) => Json(json!({ "config": config })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct HostedAccountBody {
    name: String,
}

async fn list_sync_accounts(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::sync::list_hosted_accounts(&hosted_sync_root(&state)) {
        Ok(accounts) => Json(json!({ "accounts": accounts })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn create_sync_account(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<HostedAccountBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let token = match random_token() {
        Ok(token) => token,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    match harness_engine::sync::create_hosted_account(&hosted_sync_root(&state), &body.name, &token) {
        Ok(account) => Json(json!({ "account": account, "token": token })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn delete_sync_account(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::sync::delete_hosted_account(&hosted_sync_root(&state), &id) {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error": "sync account not found" }))).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn hosted_sync_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    let account = match hosted_account_for(&state, query.token.as_deref(), &headers) {
        Ok(Some(account)) => account,
        Ok(None) => return unauthorized(),
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    match harness_engine::sync::hosted_list(&hosted_sync_root(&state), &account).await {
        Ok((own, shared)) => Json(json!({
            "owner": account.name,
            "own": own,
            "shared": shared,
        }))
        .into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct HostedSessionBody {
    meta: harness_engine::sync::RemoteMeta,
    log: String,
}

async fn hosted_sync_put(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<HostedSessionBody>,
) -> Response {
    let account = match hosted_account_for(&state, query.token.as_deref(), &headers) {
        Ok(Some(account)) => account,
        Ok(None) => return unauthorized(),
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    match harness_engine::sync::hosted_store_session(
        &hosted_sync_root(&state),
        &account,
        body.meta,
        &body.log,
    )
    .await
    {
        Ok(meta) => Json(json!({ "meta": meta })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn hosted_sync_get(
    State(state): State<Arc<AppState>>,
    Path((owner_id, session_id)): Path<(String, String)>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    match hosted_account_for(&state, query.token.as_deref(), &headers) {
        Ok(Some(_)) => {}
        Ok(None) => return unauthorized(),
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
    match harness_engine::sync::hosted_read_session(&hosted_sync_root(&state), &owner_id, &session_id).await {
        Ok(log) => log.into_response(),
        Err(error) => (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

#[derive(Deserialize)]
struct SessionSearchQuery {
    #[serde(default)]
    token: Option<String>,
    q: String,
    #[serde(default)]
    workspace: Option<String>,
}

async fn search_sessions(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SessionSearchQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let needle = query.q.trim().to_lowercase();
    if needle.is_empty() {
        return Json(json!({ "sessions": [] })).into_response();
    }
    let _guard = state.session_lock.lock().await;
    let (sessions, _) = match session::list_sessions(&state.data_dir).await {
        Ok(value) => value,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let mut results = Vec::new();
    for summary in sessions {
        if let Some(workspace) = query.workspace.as_deref() {
            if !workspace.is_empty() && summary.workspace != workspace {
                continue;
            }
        }
        let title_match = summary.title.to_lowercase().contains(&needle);
        let session = match Session::open(&state.data_dir, &summary.id).await {
            Ok(session) => session,
            Err(_) => continue,
        };
        let messages = match session.load_messages().await {
            Ok(messages) => messages,
            Err(_) => continue,
        };
        let snippet = messages.iter().find_map(|message| {
            let content = message.content.as_deref()?;
            let lower = content.to_lowercase();
            let index = lower.find(&needle)?;
            let start = lower[..index].char_indices().rev().nth(60).map(|(offset, _)| offset).unwrap_or(0);
            let end = (index + needle.len() + 80).min(content.len());
            Some(content[start..end].replace('\n', " "))
        });
        if title_match || snippet.is_some() {
            let mut value = json!(summary);
            if let Some(snippet) = snippet {
                value["snippet"] = json!(snippet);
            }
            results.push(value);
        }
        if results.len() >= 50 {
            break;
        }
    }
    Json(json!({ "sessions": results })).into_response()
}

async fn get_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let session = match Session::open(&state.data_dir, &id).await {
        Ok(session) => session,
        Err(error) => {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let index = match session::SessionIndex::load(&state.data_dir).await {
        Ok(index) => index,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let summary = match session.summary(&state.data_dir, &index).await {
        Ok(summary) => summary,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let messages = match session.load_messages().await {
        Ok(messages) => messages,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    Json(json!({ "session": summary, "messages": messages })).into_response()
}

async fn branch_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<BranchSessionBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let _guard = state.session_lock.lock().await;
    let session = match Session::open(&state.data_dir, &id).await {
        Ok(session) => session,
        Err(error) => {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let message_limit = body.message.unwrap_or(usize::MAX);
    let title = body.title.as_deref().map(str::trim).filter(|value| !value.is_empty());
    let forked = match session.fork_at(&state.data_dir, message_limit, title).await {
        Ok(forked) => forked,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let index = match session::SessionIndex::load(&state.data_dir).await {
        Ok(index) => index,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let summary = match forked.summary(&state.data_dir, &index).await {
        Ok(summary) => summary,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    Json(json!({ "session": summary })).into_response()
}

async fn submit_feedback(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<FeedbackBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if body.session.trim().is_empty() || body.message.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "session and message are required").into_response();
    }
    if body.rating != 1 && body.rating != -1 {
        return (StatusCode::BAD_REQUEST, "rating must be 1 or -1").into_response();
    }
    let reason = body
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(2_000).collect::<String>());
    match feedback::append(
        &state.data_dir,
        &FeedbackEntry::new(body.session, body.message, body.rating, reason),
    ) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

async fn patch_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<PatchSessionBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let _guard = state.session_lock.lock().await;
    let session = match Session::open(&state.data_dir, &id).await {
        Ok(session) => session,
        Err(error) => {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let mut index = match session::SessionIndex::load(&state.data_dir).await {
        Ok(index) => index,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let mut meta = index.sessions.remove(&session.id).unwrap_or_default();
    if let Some(title) = body.title {
        let title: String = title.trim().chars().take(120).collect();
        meta.title = if title.is_empty() { None } else { Some(title) };
    }
    if let Some(pinned) = body.pinned {
        meta.pinned = pinned;
    }
    index.sessions.insert(session.id.clone(), meta);
    if let Err(error) = index.save(&state.data_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    match session.summary(&state.data_dir, &index).await {
        Ok(summary) => Json(json!({ "session": summary })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    }
}

async fn delete_session(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let session = match Session::open(&state.data_dir, &id).await {
        Ok(session) => session,
        Err(error) => {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    let active = state
        .active_sessions
        .lock()
        .map(|active| active.contains(&session.id))
        .unwrap_or(true);
    if active {
        return (StatusCode::CONFLICT, Json(json!({ "error": "session is running" }))).into_response();
    }
    let _guard = state.session_lock.lock().await;
    let mut index = match session::SessionIndex::load(&state.data_dir).await {
        Ok(index) => index,
        Err(error) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    };
    if let Err(error) = session.trash(&state.data_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    index.sessions.remove(&session.id);
    if let Err(error) = index.save(&state.data_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct PatchSessionBody {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    pinned: Option<bool>,
}

async fn chat(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ChatBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if hide_remote_providers() && state.config.remote {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "remote providers are disabled while a remote provider is still active; restart Lyra in local-only mode"
            })),
        )
            .into_response();
    }
    if body.prompt.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "prompt is empty").into_response();
    }

    let (tx, rx) = mpsc::unbounded_channel::<SseEvent>();
    let position = state.queued.fetch_add(1, Ordering::SeqCst) + 1;
    let cancel = Arc::new(AtomicBool::new(false));
    let task_cancel = cancel.clone();
    let task_state = state.clone();
    tokio::spawn(async move {
        let _ = tx.send(SseEvent::Queued { position, slots: task_state.concurrency });
        // One permit per model slot; extra chats wait here.
        let _permit = task_state.slots.acquire().await;
        task_state.queued.fetch_sub(1, Ordering::SeqCst);
        if task_cancel.load(Ordering::SeqCst) {
            eprintln!("[chat] cancelled while queued");
            return;
        }
        let (session, history, workspace_path) = match body.session.as_deref() {
            Some(id) => {
                let session = match Session::open(&task_state.data_dir, id).await {
                    Ok(session) => session,
                    Err(error) => {
                        let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                        return;
                    }
                };
                let history = match session.load_for_model().await {
                    Ok(messages) => messages,
                    Err(error) => {
                        let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                        return;
                    }
                };
                let workspace = match session.workspace().await {
                    Ok(workspace) => workspace,
                    Err(error) => {
                        let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                        return;
                    }
                };
                (session, history, workspace.map(|workspace| workspace.path))
            }
            None => {
                let workspace = match body.workspace.as_deref() {
                    Some(id) => match workspaces::get(&task_state.data_dir, &task_state.config.workspace, id).await {
                        Ok(Some(workspace)) => workspace,
                        Ok(None) => {
                            let _ = tx.send(SseEvent::Error { message: format!("unknown workspace: {id}") });
                            return;
                        }
                        Err(error) => {
                            let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                            return;
                        }
                    },
                    None => workspaces::home_workspace(&task_state.config.workspace),
                };
                let session = match Session::create(&task_state.data_dir, &task_state.config.model).await {
                    Ok(session) => session,
                    Err(error) => {
                        let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                        return;
                    }
                };
                if let Err(error) = session
                    .append(json!({
                        "type": "workspace",
                        "id": workspace.id,
                        "name": workspace.name,
                        "path": workspace.path,
                    }))
                    .await
                {
                    let _ = tx.send(SseEvent::Error { message: format!("{error:#}") });
                    return;
                }
                (session, Vec::new(), Some(workspace.path))
            }
        };
        let _active = match ActiveSession::acquire(task_state.active_sessions.clone(), &session.id) {
            Some(active) => active,
            None => {
                let _ = tx.send(SseEvent::Error {
                    message: "this session is already running".to_string(),
                });
                return;
            }
        };
        // A long-context profile belongs to the chat that expanded it. Reset it
        // before a different chat runs, even if the client missed the chat
        // switch notification.
        let memory_profile = task_state.memory_profile.clone();
        let profile_session = session.id.clone();
        match tokio::task::spawn_blocking(move || {
            memory_profile.sync_session(Some(&profile_session))
        }).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => eprintln!("[memory-profile] could not reset stale chat profile: {error}"),
            Err(error) => eprintln!("[memory-profile] chat-profile sync task failed: {error}"),
        }
        let mut config = task_state.config.clone();
        let supplied_limits: Vec<u32> = [
            body.max_tokens,
            body.max_completion_tokens,
            body.max_output_tokens,
        ]
        .into_iter()
        .flatten()
        .collect();
        if supplied_limits.windows(2).any(|pair| pair[0] != pair[1]) {
            let _ = tx.send(SseEvent::Error {
                message: "conflicting token limits: max_tokens, max_completion_tokens and max_output_tokens must agree".to_string(),
            });
            return;
        }
        if let Some(limit) = supplied_limits.first().copied() {
            if limit > 65536 {
                let _ = tx.send(SseEvent::Error {
                    message: format!("max_tokens {limit} exceeds the 65536 cap"),
                });
                return;
            }
            config.max_tokens = limit;
        }
        let mode = match body.mode.as_deref() {
            None => config.mode,
            Some(value) => match harness_engine::agent::AgentMode::parse(value) {
                Some(mode) => mode,
                None => {
                    let _ = tx.send(SseEvent::Error {
                        message: format!("invalid agent mode `{value}` (use chat or orchestrator)"),
                    });
                    return;
                }
            },
        };
        config.mode = mode;
        if let Some(value) = body.tool_profile.as_deref() {
            match harness_engine::tools::ToolProfile::parse(value) {
                Some(profile) => config.tool_profile = profile,
                None => {
                    let _ = tx.send(SseEvent::Error {
                        message: format!("invalid tool profile `{value}` (use lean or full)"),
                    });
                    return;
                }
            }
        }
        let profile = permissions::active();
        match profile.sandbox {
            permissions::SandboxMode::ReadOnly => config.policy = ToolPolicy::ReadOnly,
            permissions::SandboxMode::WorkspaceWrite => {
                config.policy = ToolPolicy::Full;
                for pattern in ["host_bash", "mcp__*", "plugin__*"] {
                    if !config.scopes.deny.iter().any(|item| item == pattern) {
                        config.scopes.deny.push(pattern.to_string());
                    }
                }
            }
            permissions::SandboxMode::DangerFullAccess => config.policy = ToolPolicy::Full,
        }
        if let Some(permission) = body.permission.as_deref() {
            match permission {
                "read-only" => config.policy = ToolPolicy::ReadOnly,
                "workspace-write" => {
                    config.policy = ToolPolicy::Full;
                    for pattern in ["host_bash", "mcp__*", "plugin__*"] {
                        if !config.scopes.deny.iter().any(|item| item == pattern) {
                            config.scopes.deny.push(pattern.to_string());
                        }
                    }
                }
                "full-access" => {
                    config.policy = ToolPolicy::Full;
                    config.scopes.deny.retain(|item| item != "host_bash");
                }
                "accept-edits" => {
                    config.policy = ToolPolicy::Full;
                    config.scopes.deny.retain(|item| item != "host_bash");
                    config.scopes.rules.retain(|rule| rule.action != "shell");
                    config.scopes.rules.push(PermissionRule::new("shell", "*", PermissionEffect::Ask));
                }
                other => {
                    let _ = tx.send(SseEvent::Error {
                        message: format!("invalid permission `{other}` (use read-only, workspace-write, or full-access)"),
                    });
                    return;
                }
            }
        }
        if mode == harness_engine::agent::AgentMode::Orchestrator {
            config.max_depth = config.max_depth.max(2);
            config.max_children = config.max_children.max(4);
        }
        let plan_mode = body.plan.unwrap_or(false);
        if plan_mode {
            config.policy = ToolPolicy::ReadOnly;
            config.mode = harness_engine::agent::AgentMode::Chat;
            config.max_children = 0;
            config.max_depth = 0;
        }
        if let Some(web) = body.web {
            config.web = web;
        }
        if !config.remote && config.web {
            config.allow_downloads = true;
        }
        if let Some(documents) = body.documents {
            config.documents = documents;
        }
        if let Some(path) = workspace_path {
            if !std::path::Path::new(&path).is_dir() {
                let _ = tx.send(SseEvent::Error { message: format!("workspace is not a directory: {path}") });
                return;
            }
            config.workspace = PathBuf::from(path);
        }
        config.cancel = Some(task_cancel.clone());
        if let Some(effort) = body.effort.as_deref() {
            config.reasoning_effort = Some(effort.to_string());
        }
        if config.mode == harness_engine::agent::AgentMode::Orchestrator {
            config.max_depth = config.max_depth.max(2);
            config.max_children = config.max_children.max(4);
        } else if let Some(teamwork) = body.teamwork {
            config.max_depth = if teamwork { 2 } else { 0 };
            config.max_children = if teamwork { 4 } else { 0 };
        }
        config.disabled_skills = body.disabled_skills.clone();
        config.disabled_plugins = body.disabled_plugins.clone();
        config.approver = if task_state.auto_approve {
            approval::auto()
        } else {
            Arc::new(SseApprover {
                tx: tx.clone(),
                pending: task_state.pending_approvals.clone(),
                session: session.id.clone(),
                counter: AtomicU64::new(0),
                cancel: task_cancel.clone(),
            })
        };
        let allow_memory_profile = !config.remote;
        let mut sink = ChannelSink {
            tx: tx.clone(),
            memory_profile: task_state.memory_profile.clone(),
            allow_memory_profile,
        };
        let images: Vec<String> = body
            .attachments
            .iter()
            .filter(|attachment| attachment.data.starts_with("data:image/"))
            .take(4)
            .map(|attachment| attachment.data.clone())
            .collect();
        let mut subagent_events = harness_engine::orchestrator::AsyncRegistry::global().subscribe();
        let subagent_tx = tx.clone();
        let subagent_session = session.id.clone();
        let subagent_forward = tokio::spawn(async move {
            while let Ok(task) = subagent_events.recv().await {
                if task.parent_session != subagent_session {
                    continue;
                }
                let _ = subagent_tx.send(SseEvent::Subagent {
                    task_id: task.task_id,
                    state: task.state,
                    detail: task.detail,
                });
            }
        });
        let prompt = if plan_mode {
            format!("[Plan mode: read-only. Do not edit files or run shell commands. Explore, inspect, and produce a concrete plan with risks and next steps.]\n\n{}", body.prompt)
        } else {
            body.prompt.clone()
        };
        let outcome = agent::run_with_images(config, &session, &prompt, history, images, &mut sink).await;
        subagent_forward.abort();
        match outcome {
            Ok(outcome) => {
                let usage = outcome.usage;
                let cached_tokens = usage
                    .as_ref()
                    .map(|usage| usage.cache_hit_tokens())
                    .unwrap_or(0);
                let _ = tx.send(SseEvent::Done {
                    session: session.id.clone(),
                    prompt_tokens: usage.as_ref().map(|usage| usage.prompt_tokens).unwrap_or(0),
                    completion_tokens: usage.as_ref().map(|usage| usage.completion_tokens).unwrap_or(0),
                    cached_tokens,
                });
            }
            Err(error) => {
                let message = format!("{error:#}");
                if message.contains("cancelled") {
                    eprintln!("[chat] cancelled");
                } else {
                    let _ = tx.send(SseEvent::Error { message });
                }
            }
        }
    });

    // Dropping the response body (client abort) sets the flag so the agent
    // stops at the next chunk instead of generating into a dead stream.
    let guard = CancelOnDrop(cancel);
    let stream = UnboundedReceiverStream::new(rx).map(move |event| {
        let _ = &guard;
        Ok::<_, Infallible>(to_event(event))
    });
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(10))
                .text("keep-alive"),
        )
        .into_response();
    response.headers_mut().insert(
        axum::http::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

#[derive(Deserialize)]
struct MemoryQuery {
    token: Option<String>,
    workspace: String,
}

async fn memory_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<MemoryQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let workspace = match workspaces::get(&state.data_dir, &state.config.workspace, &query.workspace).await {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(json!({"error": "unknown workspace"}))).into_response(),
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error.to_string()}))).into_response(),
    };
    match harness_engine::memory::list(&state.data_dir, &workspace.path) {
        Ok(entries) => Json(json!({"entries": entries})).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

#[derive(Deserialize)]
struct MemoryPinBody {
    id: i64,
    pinned: bool,
}

async fn memory_pin(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<MemoryPinBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::memory::set_pinned(&state.data_dir, body.id, body.pinned) {
        Ok(true) => Json(json!({"ok": true})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "memory entry not found"}))).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn memory_forget(
    State(state): State<Arc<AppState>>,
    Path(id): Path<i64>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::memory::forget(&state.data_dir, id) {
        Ok(true) => Json(json!({"ok": true})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "memory entry not found"}))).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

#[derive(Deserialize)]
struct DocumentsQuery {
    #[serde(default)]
    token: Option<String>,
    workspace: String,
}

#[derive(Deserialize)]
struct DocumentSourceBody {
    workspace: String,
    path: String,
    #[serde(default)]
    include_code: bool,
}

#[derive(Deserialize)]
struct DocumentWorkspaceBody {
    workspace: String,
}

#[derive(Deserialize)]
struct DocumentSearchQuery {
    #[serde(default)]
    token: Option<String>,
    workspace: String,
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

async fn document_workspace(
    state: &AppState,
    id: &str,
) -> std::result::Result<harness_engine::workspaces::Workspace, Response> {
    match harness_engine::workspaces::get(&state.data_dir, &state.config.workspace, id).await {
        Ok(Some(workspace)) => Ok(workspace),
        Ok(None) => Err((StatusCode::NOT_FOUND, Json(json!({"error": "unknown workspace"}))).into_response()),
        Err(error) => Err(
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error.to_string()}))).into_response(),
        ),
    }
}

async fn documents_list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DocumentsQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &query.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let path = std::path::Path::new(&workspace.path);
    match (
        harness_engine::documents::list_sources(&state.data_dir, path),
        harness_engine::documents::list_files(&state.data_dir, path),
    ) {
        (Ok(sources), Ok(files)) => Json(json!({ "sources": sources, "files": files })).into_response(),
        (Err(error), _) | (_, Err(error)) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response()
        }
    }
}

enum DocumentAction {
    Add { source: String, include_code: bool },
    Remove { source: String },
    Reindex,
}

fn spawn_document_action(
    state: &Arc<AppState>,
    workspace_id: &str,
    workspace_path: &str,
    action: DocumentAction,
) -> tokio::task::JoinHandle<std::result::Result<harness_engine::documents::IndexReport, String>> {
    let data = state.data_dir.clone();
    let workspace = workspace_path.to_string();
    let progress_key = workspace_id.to_string();
    let progress_state = state.clone();
    if let Ok(mut map) = state.document_progress.lock() {
        map.insert(
            progress_key.clone(),
            harness_engine::documents::IndexProgress {
                processed: 0,
                total: 0,
                current: "starting".to_string(),
            },
        );
    }
    tokio::task::spawn_blocking(move || {
        let mut progress = |value: &harness_engine::documents::IndexProgress| {
            if let Ok(mut map) = progress_state.document_progress.lock() {
                map.insert(progress_key.clone(), value.clone());
            }
        };
        let data = std::path::Path::new(&data);
        let workspace = std::path::Path::new(&workspace);
        let result = match action {
            DocumentAction::Add { source, include_code } => {
                harness_engine::documents::add_source_with_progress(
                    data,
                    workspace,
                    std::path::Path::new(&source),
                    include_code,
                    &mut progress,
                )
            }
            DocumentAction::Remove { source } => {
                harness_engine::documents::remove_source_with_progress(
                    data,
                    workspace,
                    std::path::Path::new(&source),
                    &mut progress,
                )
            }
            DocumentAction::Reindex => {
                harness_engine::documents::reindex_with_progress(data, workspace, &mut progress)
            }
        };
        result.map_err(|error| format!("{error:#}"))
    })
}

async fn documents_add_source(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<DocumentSourceBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &body.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let workspace_id = body.workspace.clone();
    let result = spawn_document_action(
        &state,
        &workspace_id,
        &workspace.path,
        DocumentAction::Add {
            source: body.path,
            include_code: body.include_code,
        },
    )
    .await;
    if let Ok(mut map) = state.document_progress.lock() {
        map.remove(&workspace_id);
    }
    match result {
        Ok(Ok(report)) => Json(json!({ "report": report })).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, Json(json!({"error": error}))).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error.to_string()}))).into_response()
        }
    }
}

async fn documents_remove_source(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<DocumentSourceBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &body.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let workspace_id = body.workspace.clone();
    let result = spawn_document_action(
        &state,
        &workspace_id,
        &workspace.path,
        DocumentAction::Remove { source: body.path },
    )
    .await;
    if let Ok(mut map) = state.document_progress.lock() {
        map.remove(&workspace_id);
    }
    match result {
        Ok(Ok(report)) => Json(json!({ "report": report })).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, Json(json!({"error": error}))).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error.to_string()}))).into_response()
        }
    }
}

async fn documents_reindex(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<DocumentWorkspaceBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &body.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let workspace_id = body.workspace.clone();
    let result = spawn_document_action(&state, &workspace_id, &workspace.path, DocumentAction::Reindex).await;
    if let Ok(mut map) = state.document_progress.lock() {
        map.remove(&workspace_id);
    }
    match result {
        Ok(Ok(report)) => Json(json!({ "report": report })).into_response(),
        Ok(Err(error)) => (StatusCode::BAD_REQUEST, Json(json!({"error": error}))).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error.to_string()}))).into_response()
        }
    }
}

async fn documents_search(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DocumentSearchQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &query.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let limit = query.limit.unwrap_or(5).clamp(1, 8);
    match harness_engine::documents::search(
        &state.data_dir,
        std::path::Path::new(&workspace.path),
        &query.q,
        limit,
    ) {
        Ok(hits) => Json(json!({ "hits": hits })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn documents_progress(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DocumentsQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let workspace = match document_workspace(&state, &query.workspace).await {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let _ = workspace;
    let progress = state
        .document_progress
        .lock()
        .ok()
        .and_then(|map| map.get(&query.workspace).cloned());
    Json(json!({ "progress": progress })).into_response()
}

#[derive(Deserialize)]
struct PromptTemplateBody {
    #[serde(default)]
    id: Option<String>,
    title: String,
    #[serde(default)]
    description: String,
    content: String,
}

#[derive(Deserialize)]
struct WorkflowPresetBody {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    prompt: String,
    settings: harness_engine::presets::WorkflowSettings,
}

async fn prompt_templates(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::list_prompt_templates() {
        Ok(templates) => Json(json!({ "templates": templates })).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response()
        }
    }
}

async fn save_prompt_template(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<PromptTemplateBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::save_prompt_template(
        body.id.as_deref(),
        &body.title,
        &body.description,
        &body.content,
    ) {
        Ok(template) => Json(json!({ "template": template })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn delete_prompt_template(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::delete_prompt_template(&id) {
        Ok(true) => Json(json!({"ok": true})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "prompt template not found"}))).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn workflow_presets(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::list_workflow_presets() {
        Ok(presets) => Json(json!({ "presets": presets })).into_response(),
        Err(error) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response()
        }
    }
}

async fn save_workflow_preset(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<WorkflowPresetBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::save_workflow_preset(
        body.id.as_deref(),
        &body.name,
        &body.description,
        &body.prompt,
        body.settings,
    ) {
        Ok(preset) => Json(json!({ "preset": preset })).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn delete_workflow_preset(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match harness_engine::presets::delete_workflow_preset(&id) {
        Ok(true) => Json(json!({"ok": true})).into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({"error": "workflow preset not found"}))).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

#[derive(Deserialize)]
struct UndoBody {
    session: String,
}

async fn undo(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<UndoBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if state.active_sessions.lock().map(|set| set.contains(&body.session)).unwrap_or(true) {
        return (StatusCode::CONFLICT, Json(json!({"error": "cannot undo while this session is running"}))).into_response();
    }
    {
        let mut undoing = match state.undoing.lock() {
            Ok(undoing) => undoing,
            Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "undo lock poisoned"}))).into_response(),
        };
        if !undoing.insert(body.session.clone()) {
            return (StatusCode::CONFLICT, Json(json!({"error": "another undo is already in progress"}))).into_response();
        }
    }
    let response = async {
    let session = match Session::open(&state.data_dir, &body.session).await {
        Ok(session) => session,
        Err(error) => return (StatusCode::NOT_FOUND, Json(json!({"error": format!("{error:#}")}))).into_response(),
    };
    let workspace = match session.workspace().await {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return (StatusCode::BAD_REQUEST, Json(json!({"error": "session has no workspace"}))).into_response(),
        Err(error) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": format!("{error:#}")}))).into_response(),
    };
    match harness_engine::snapshot::restore_last(std::path::Path::new(&workspace.path), &state.data_dir, &session.id).await {
        Ok(message) => match session.rewind_last_turn().await {
            Ok(prompt) => Json(json!({"message": message, "prompt": prompt})).into_response(),
            Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("files restored, but conversation rewind failed: {error:#}")}))).into_response(),
        },
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
    }.await;
    if let Ok(mut undoing) = state.undoing.lock() { undoing.remove(&body.session); }
    response
}

async fn permission_get(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    Json(json!({
        "active": permissions::active(),
        "profiles": permissions::builtins(),
    })).into_response()
}

#[derive(Deserialize)]
struct PermissionBody {
    name: String,
}

async fn permission_set(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<PermissionBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match permissions::set(&body.name) {
        Ok(profile) => Json(json!({"profile": profile})).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({"error": format!("{error:#}")}))).into_response(),
    }
}

async fn prompt_permissions_get(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    Json(json!({ "enabled": permissions::prompt_permissions_enabled() })).into_response()
}

#[derive(Deserialize)]
struct PromptPermissionsBody {
    enabled: bool,
}

async fn prompt_permissions_set(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<PromptPermissionsBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    match permissions::set_prompt_permissions_enabled(body.enabled) {
        Ok(()) => Json(json!({ "enabled": body.enabled })).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{error:#}") })),
        )
            .into_response(),
    }
}

async fn git_repositories_get(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    Json(json!({ "repositories": permissions::git_repositories() })).into_response()
}

#[derive(Deserialize)]
struct GitRepositoryBody {
    action: String,
    path: String,
}

async fn git_repositories_set(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<GitRepositoryBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let path = std::path::Path::new(&body.path);
    let result = match body.action.as_str() {
        "add" => permissions::add_git_repository(path).map(|_| ()),
        "remove" => permissions::remove_git_repository(path),
        other => Err(anyhow::anyhow!("unknown git repository action `{other}`")),
    };
    match result {
        Ok(()) => Json(json!({ "repositories": permissions::git_repositories() })).into_response(),
        Err(error) => {
            (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response()
        }
    }
}

async fn mode_get(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    Json(json!({ "mode": harness_engine::agent::AgentMode::load().as_str() })).into_response()
}

#[derive(Deserialize)]
struct ModeBody {
    mode: String,
}

async fn mode_set(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ModeBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let Some(mode) = harness_engine::agent::AgentMode::parse(&body.mode) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid mode; use chat or orchestrator" }))).into_response();
    };
    if let Err(error) = mode.save() {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("saving mode: {error}") }))).into_response();
    }
    Json(json!({ "mode": mode.as_str() })).into_response()
}

async fn orchestrator_tasks(
    State(state): State<Arc<AppState>>,
    Query(query): Query<OrchestratorQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token.clone() }, &headers) {
        return unauthorized();
    }
    let registry = harness_engine::orchestrator::AsyncRegistry::global();
    let tasks = match query.session.as_deref() {
        Some(session) => registry.snapshot_for_session(session),
        None => registry.snapshot(),
    };
    Json(json!({ "tasks": tasks })).into_response()
}

async fn orchestrator_plans(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let ledger = harness_engine::orchestrator::Ledger::new();
    let mut plans = Vec::new();
    for plan_id in ledger.all_plan_ids().unwrap_or_default() {
        if let Ok(plan) = ledger.load_plan(&plan_id) {
            plans.push(plan);
        }
    }
    Json(json!({ "plans": plans })).into_response()
}

async fn orchestrator_complete(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let ledger = harness_engine::orchestrator::Ledger::new();
    match ledger.finish_plan(&id, "complete") {
        Ok(()) => Json(json!({ "ok": true, "plan_id": id })).into_response(),
        Err(error) => (StatusCode::NOT_FOUND, format!("{error:#}")).into_response(),
    }
}

async fn orchestrator_terminate(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    if harness_engine::orchestrator::AsyncRegistry::global().terminate(&id) {
        Json(json!({ "ok": true, "task_id": id })).into_response()
    } else {
        (StatusCode::NOT_FOUND, "unknown task").into_response()
    }
}

async fn approval(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<ApprovalBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let sender = state.pending_approvals.lock().await.remove(&body.id);
    match sender {
        Some(sender) => {
            let _ = sender.send(body.decision);
            (StatusCode::OK, "ok").into_response()
        }
        None => (StatusCode::NOT_FOUND, "unknown or already handled approval").into_response(),
    }
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, "unauthorized").into_response()
}

fn authorized(state: &AppState, query: &AuthQuery, headers: &HeaderMap) -> bool {
    if let Some(token) = &query.token {
        if token_eq(token, &state.token) {
            return true;
        }
    }
    if let Some(value) = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()) {
        if let Some(token) = value.strip_prefix("Bearer ") {
            if token_eq(token, &state.token) {
                return true;
            }
        }
    }
    false
}

fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for index in 0..a.len() {
        diff |= a[index] ^ b[index];
    }
    diff == 0
}

fn random_token() -> Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .context("reading /dev/urandom")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(""))
}

#[derive(Deserialize)]
struct ArtifactQuery {
    token: Option<String>,
    path: String,
}

fn artifact_mime(extension: &str) -> Option<&'static str> {
    match extension.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "pdf" => Some("application/pdf"),
        "zip" => Some("application/zip"),
        "gz" => Some("application/gzip"),
        "tar" => Some("application/x-tar"),
        "mp4" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "bin" => Some("application/octet-stream"),
        "txt" | "log" => Some("text/plain; charset=utf-8"),
        "md" => Some("text/markdown; charset=utf-8"),
        "json" => Some("application/json; charset=utf-8"),
        "html" | "htm" => Some("text/html; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "js" | "mjs" => Some("text/javascript; charset=utf-8"),
        "ts" | "tsx" | "jsx" | "py" | "sh" | "rs" | "toml" | "yaml" | "yml" | "xml" => {
            Some("text/plain; charset=utf-8")
        }
        _ => None,
    }
}

async fn artifact(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ArtifactQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &AuthQuery { token: query.token }, &headers) {
        return unauthorized();
    }
    let requested = std::path::PathBuf::from(&query.path);
    let path = if requested.is_absolute() {
        requested
    } else {
        state.config.workspace.join(requested)
    };
    let root = match state.config.workspace.canonicalize() {
        Ok(root) => root,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "workspace unavailable").into_response(),
    };
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(_) => return (StatusCode::NOT_FOUND, "artifact not found").into_response(),
    };
    if !path.starts_with(&root) {
        return (StatusCode::FORBIDDEN, "artifact escapes workspace").into_response();
    }
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return (StatusCode::NOT_FOUND, "artifact not found").into_response(),
    };
    if metadata.len() > 25 * 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "artifact is too large").into_response();
    }
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    let Some(mime) = artifact_mime(extension) else {
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported artifact type").into_response();
    };
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => return (StatusCode::NOT_FOUND, "artifact not found").into_response(),
    };
    let mut response_headers = HeaderMap::new();
    response_headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    response_headers.insert(CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    response_headers.insert(
        axum::http::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    (response_headers, bytes).into_response()
}

fn automations_path(state: &AppState) -> PathBuf {
    state.data_dir.join("automations.json")
}

async fn save_automations(state: &AppState) -> Result<()> {
    let tasks = state.automations.lock().await.clone();
    automations::save(&automations_path(state), &tasks).await
}

async fn list_automations(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let tasks = state.automations.lock().await.clone();
    Json(json!({ "tasks": tasks })).into_response()
}

#[derive(Deserialize)]
struct AutomationCreateBody {
    title: String,
    prompt: String,
    frequency: String,
    time: String,
    weekday: Option<u32>,
    kind: Option<String>,
}

async fn create_automation(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<AutomationCreateBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let task = match automations::create(
        body.title,
        body.prompt,
        body.frequency,
        body.time,
        body.weekday,
        body.kind.unwrap_or_else(|| "prompt".to_string()),
    ) {
        Ok(task) => task,
        Err(error) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{error:#}") }))).into_response(),
    };
    state.automations.lock().await.push(task.clone());
    if let Err(error) = save_automations(&state).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    Json(json!({ "task": task })).into_response()
}

#[derive(Deserialize)]
struct AutomationActionBody {
    action: String,
}

async fn update_automation(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
    Json(body): Json<AutomationActionBody>,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let action = body.action.as_str();
    let mut run_task = None;
    {
        let mut tasks = state.automations.lock().await;
        let Some(task) = tasks.iter_mut().find(|task| task.id == id) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": "automation task not found" }))).into_response();
        };
        match action {
            "pause" => {
                task.paused = true;
                task.next_run = None;
            }
            "resume" => {
                task.paused = false;
                task.ended = false;
                task.next_run = automations::next_run_at(&task.frequency, &task.time, task.weekday, Local::now()).ok();
            }
            "end" => {
                task.ended = true;
                task.paused = false;
                task.next_run = None;
            }
            "run" => run_task = Some(task.clone()),
            other => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("unknown automation action `{other}`") }))).into_response();
            }
        }
    }
    if let Err(error) = save_automations(&state).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    if let Some(task) = run_task {
        tokio::spawn(run_automation(state.clone(), task));
    }
    Json(json!({ "ok": true })).into_response()
}

async fn delete_automation(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(query): Query<AuthQuery>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&state, &query, &headers) {
        return unauthorized();
    }
    let mut tasks = state.automations.lock().await;
    let before = tasks.len();
    tasks.retain(|task| task.id != id);
    if tasks.len() == before {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "automation task not found" }))).into_response();
    }
    drop(tasks);
    if let Err(error) = save_automations(&state).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": format!("{error:#}") }))).into_response();
    }
    Json(json!({ "ok": true })).into_response()
}

struct AutomationSink;

impl EventSink for AutomationSink {}

async fn run_health_snapshot(workspace: &std::path::Path) -> String {
    let script = std::env::var("HOME")
        .map(|home| format!("{home}/.local/bin/sirius-harness-health"))
        .unwrap_or_else(|_| "sirius-harness-health".to_string());
    let mut command = tokio::process::Command::new("/bin/sh");
    command.arg(script);
    command.current_dir(workspace);
    command.kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(150), command.output()).await {
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.trim().is_empty() {
                text.push_str("\n== stderr ==\n");
                text.push_str(&stderr);
            }
            if !output.status.success() {
                text.push_str(&format!("\n== exit: {} ==\n", output.status));
            }
            let verdict = if text.contains("GPG signature verification error")
                || text.contains("checksum")
                || text.contains("inactive")
                || text.to_ascii_lowercase().contains("failed")
            {
                "DEGRADED"
            } else {
                "HEALTHY"
            };
            format!("HEALTH: {verdict}\n\n{text}")
        }
        Ok(Err(error)) => format!("automation error: {error:#}"),
        Err(_) => "automation error: health snapshot timed out".to_string(),
    }
}

async fn run_automation(state: Arc<AppState>, task: AutomationTask) {
    let _permit = match state.slots.acquire().await {
        Ok(permit) => permit,
        Err(_) => return,
    };
    if task.kind == "health" {
        let result = async {
            let session = Session::create(&state.data_dir, &state.config.model).await?;
            let text = run_health_snapshot(&state.config.workspace).await;
            session
                .append(json!({"type":"message","message":{"role":"user","content":"System health check"}}))
                .await?;
            session
                .append(json!({"type":"message","message":{"role":"assistant","content":text}}))
                .await?;
            Ok::<(String, String), anyhow::Error>((text, session.id))
        }
        .await;
        let (text, session_id) = match result {
            Ok((text, session_id)) => (text, Some(session_id)),
            Err(error) => (format!("automation error: {error:#}"), None),
        };
        let preview: String = text.chars().take(2000).collect();
        let mut tasks = state.automations.lock().await;
        if let Some(entry) = tasks.iter_mut().find(|entry| entry.id == task.id) {
            entry.last_result = Some(preview);
            entry.last_session = session_id;
            entry.last_run = Some(Local::now().timestamp());
        }
        drop(tasks);
        let _ = save_automations(&state).await;
        return;
    }
    if hide_remote_providers() && state.config.remote {
        let mut tasks = state.automations.lock().await;
        if let Some(entry) = tasks.iter_mut().find(|entry| entry.id == task.id) {
            entry.last_result = Some(
                "automation blocked: remote providers are disabled; restart Lyra in local-only mode"
                    .to_string(),
            );
            entry.last_run = Some(Local::now().timestamp());
        }
        drop(tasks);
        let _ = save_automations(&state).await;
        return;
    }
    let result = async {
        let session = Session::create(&state.data_dir, &state.config.model).await?;
        let mut sink = AutomationSink;
        let mut config = state.config.clone();
        config.approver = approval::automation();
        let outcome = agent::run(config, &session, &task.prompt, Vec::new(), &mut sink).await?;
        Ok::<(String, String), anyhow::Error>((outcome.content, session.id))
    }
    .await;
    let (text, session_id) = match result {
        Ok((text, session_id)) => (text, Some(session_id)),
        Err(error) => (format!("automation error: {error:#}"), None),
    };
    let preview: String = text.chars().take(2000).collect();
    let mut tasks = state.automations.lock().await;
    if let Some(entry) = tasks.iter_mut().find(|entry| entry.id == task.id) {
        entry.last_result = Some(preview);
        entry.last_session = session_id;
        entry.last_run = Some(Local::now().timestamp());
    }
    drop(tasks);
    let _ = save_automations(&state).await;
}

async fn automation_loop(state: Arc<AppState>) {
    let mut interval = tokio::time::interval(Duration::from_secs(30));
    loop {
        interval.tick().await;
        let now = Local::now().timestamp();
        let mut due = Vec::new();
        {
            let mut tasks = state.automations.lock().await;
            for task in tasks.iter_mut() {
                if task.paused || task.ended || task.next_run.is_none() {
                    continue;
                }
                if task.next_run.unwrap_or(i64::MAX) <= now {
                    task.last_run = Some(now);
                    task.next_run = automations::next_run_at(
                        &task.frequency,
                        &task.time,
                        task.weekday,
                        Local::now(),
                    )
                    .ok();
                    due.push(task.clone());
                }
            }
        }
        if !due.is_empty() {
            let _ = save_automations(&state).await;
            for task in due {
                tokio::spawn(run_automation(state.clone(), task));
            }
        }
    }
}

#[derive(Deserialize)]
struct AuthQuery {
    token: Option<String>,
}

#[derive(Deserialize)]
struct OrchestratorQuery {
    token: Option<String>,
    session: Option<String>,
}

#[derive(serde::Deserialize)]
struct McpVerifyBody {
    name: String,
}

#[derive(Deserialize)]
struct ChatBody {
    prompt: String,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    attachments: Vec<ChatAttachment>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    max_completion_tokens: Option<u32>,
    #[serde(default)]
    max_output_tokens: Option<u32>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    plan: Option<bool>,
    #[serde(default)]
    web: Option<bool>,
    #[serde(default)]
    documents: Option<bool>,
    #[serde(default)]
    teamwork: Option<bool>,
    #[serde(default)]
    tool_profile: Option<String>,
    #[serde(default)]
    permission: Option<String>,
    #[serde(default, alias = "disabledSkills")]
    disabled_skills: Vec<String>,
    #[serde(default, alias = "disabledPlugins")]
    disabled_plugins: Vec<String>,
}

#[derive(Deserialize)]
struct ChatAttachment {
    #[serde(default)]
    name: String,
    #[serde(default)]
    data: String,
}

#[derive(Deserialize)]
struct BranchSessionBody {
    #[serde(default)]
    message: Option<usize>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
struct FeedbackBody {
    session: String,
    message: String,
    rating: i8,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct ApprovalBody {
    id: String,
    decision: bool,
}

fn to_event(event: SseEvent) -> Event {
    match event {
        SseEvent::Session(session) => Event::default()
            .event("session")
            .data(json!({ "session": session }).to_string()),
        SseEvent::Queued { position, slots } => Event::default().event("queued").data(json!({ "position": position, "slots": slots }).to_string()),
        SseEvent::Token(text) => Event::default().event("token").data(json!({ "text": text }).to_string()),
        SseEvent::Reasoning(text) => Event::default().event("reasoning").data(json!({ "text": text }).to_string()),
        SseEvent::Step(step) => Event::default().event("step").data(json!({ "step": step }).to_string()),
        SseEvent::ToolCall { name, arguments } => Event::default()
            .event("tool_call")
            .data(json!({ "name": name, "arguments": arguments }).to_string()),
        SseEvent::ToolResult { chars, preview } => Event::default()
            .event("tool_result")
            .data(json!({ "chars": chars, "preview": preview }).to_string()),
        SseEvent::Notice(message) => Event::default().event("notice").data(json!({ "message": message }).to_string()),
        SseEvent::Subagent { task_id, state, detail } => Event::default()
            .event("subagent")
            .data(json!({ "task_id": task_id, "state": state, "detail": detail }).to_string()),
        SseEvent::Approval { id, name, arguments, reason } => Event::default()
            .event("approval")
            .data(json!({ "id": id, "name": name, "arguments": arguments, "reason": reason }).to_string()),
        SseEvent::LoopDiagnostic { kind, detail } => Event::default()
            .event("loop_diagnostic")
            .data(json!({ "kind": kind, "detail": detail }).to_string()),
        SseEvent::Done { session, prompt_tokens, completion_tokens, cached_tokens } => {
            let cache_miss_tokens = prompt_tokens.saturating_sub(cached_tokens);
            let cache_hit_rate = if prompt_tokens == 0 {
                0.0
            } else {
                cached_tokens as f64 / prompt_tokens as f64
            };
            Event::default()
                .event("done")
                .data(
                    json!({
                        "session": session,
                        "prompt_tokens": prompt_tokens,
                        "completion_tokens": completion_tokens,
                        "cached_tokens": cached_tokens,
                        "cache_miss_tokens": cache_miss_tokens,
                        "cache_hit_rate": cache_hit_rate,
                    })
                    .to_string(),
                )
        }
        SseEvent::Error { message } => Event::default()
            .event("error")
            .data(json!({ "message": message }).to_string()),
    }
}

struct ActiveSession {
    id: String,
    set: Arc<StdMutex<HashSet<String>>>,
}

impl ActiveSession {
    fn acquire(set: Arc<StdMutex<HashSet<String>>>, id: &str) -> Option<Self> {
        let inserted = {
            let mut active = set.lock().ok()?;
            active.insert(id.to_string())
        };
        if !inserted {
            return None;
        }
        Some(Self { id: id.to_string(), set })
    }
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        if let Ok(mut active) = self.set.lock() {
            active.remove(&self.id);
        }
    }
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

async fn wait_for_cancel(cancel: Arc<AtomicBool>) {
    while !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

struct SseApprover {
    tx: mpsc::UnboundedSender<SseEvent>,
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    session: String,
    counter: AtomicU64,
    cancel: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl Approver for SseApprover {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        // The shared Settings switch disables permission prompts. Auto-approve
        // here so Lyra and Deneb never wait for an approval the user opted out
        // of; the selected session permission and sandbox still gate tools.
        if !permissions::prompt_permissions_enabled() {
            return true;
        }
        let id = format!(
            "{}-{}",
            self.session,
            self.counter.fetch_add(1, Ordering::SeqCst)
        );
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().await.insert(id.clone(), sender);
        let _ = self.tx.send(SseEvent::Approval {
            id: id.clone(),
            name: request.name.clone(),
            arguments: request.arguments.clone(),
            reason: request.reason.clone(),
        });
        let decision = tokio::select! {
            result = receiver => result.unwrap_or(false),
            _ = wait_for_cancel(self.cancel.clone()) => false,
        };
        self.pending.lock().await.remove(&id);
        decision
    }
}

struct ChannelSink {
    tx: mpsc::UnboundedSender<SseEvent>,
    memory_profile: Arc<MemoryProfileManager>,
    allow_memory_profile: bool,
}

impl EventSink for ChannelSink {
    fn session(&mut self, id: &str) {
        let _ = self.tx.send(SseEvent::Session(id.to_string()));
    }

    fn step(&mut self, step: usize) {
        let _ = self.tx.send(SseEvent::Step(step));
    }

    fn token(&mut self, text: &str) {
        let _ = self.tx.send(SseEvent::Token(text.to_string()));
    }

    fn reasoning(&mut self, text: &str) {
        let _ = self.tx.send(SseEvent::Reasoning(text.to_string()));
    }

    fn tool_call(&mut self, name: &str, arguments: &str) {
        let _ = self.tx.send(SseEvent::ToolCall {
            name: name.to_string(),
            arguments: arguments.to_string(),
        });
    }

    fn tool_result(&mut self, result: &str) {
        let chars = result.chars().count();
        let _ = self.tx.send(SseEvent::ToolResult {
            chars,
            preview: result.to_string(),
        });
    }

    fn notice(&mut self, text: &str) {
        let _ = self.tx.send(SseEvent::Notice(text.to_string()));
    }

    fn loop_detected(&mut self, kind: &str, detail: &str) {
        let _ = self.tx.send(SseEvent::LoopDiagnostic {
            kind: kind.to_string(),
            detail: detail.to_string(),
        });
    }

    fn request_context(
        &mut self,
        session: &str,
        required: usize,
        current_limit: usize,
    ) -> Option<usize> {
        if !self.allow_memory_profile {
            return None;
        }
        self.memory_profile.promote(session, required, current_limit)
    }

    fn subagent(&mut self, task_id: &str, state: &str, detail: &str) {
        let _ = self.tx.send(SseEvent::Subagent {
            task_id: task_id.to_string(),
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }

    fn usage(&mut self, _prompt: u64, _completion: u64, _cached: u64) {}
}

#[cfg(test)]
mod loop_event_tests {
    use super::{ChannelSink, MemoryProfileManager, SseEvent};
    use harness_engine::agent::EventSink;
    use std::sync::Arc;
    use tokio::sync::mpsc;

    #[test]
    fn loop_diagnostics_are_forwarded_to_the_client_channel() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut sink = ChannelSink {
            tx,
            memory_profile: Arc::new(MemoryProfileManager::default()),
            allow_memory_profile: false,
        };
        sink.loop_detected("repeated_tool", "same arguments");
        match rx.try_recv().expect("loop event") {
            SseEvent::LoopDiagnostic { kind, detail } => {
                assert_eq!(kind, "repeated_tool");
                assert_eq!(detail, "same arguments");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}

#[cfg(test)]
mod model_path_tests {
    use super::resolve_model_path_in;

    /// Build a home directory containing a models directory and a model file,
    /// plus a sibling secret file for the traversal cases.
    fn fixture(tag: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("harness-modelpath-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".local/share/llama.cpp/models/sub")).unwrap();
        std::fs::write(home.join(".local/share/llama.cpp/models/model.gguf"), b"x").unwrap();
        std::fs::write(home.join(".local/share/llama.cpp/models/sub/nested.gguf"), b"x").unwrap();
        std::fs::write(home.join("secret.txt"), b"x").unwrap();
        home
    }

    #[test]
    fn accepts_a_model_in_the_models_directory() {
        let home = fixture("ok");
        let path = home.join(".local/share/llama.cpp/models/model.gguf");
        let resolved = resolve_model_path_in(&home, &path.display().to_string()).unwrap();
        assert!(resolved.ends_with("model.gguf"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn accepts_a_model_in_a_subdirectory() {
        let home = fixture("sub");
        let path = home.join(".local/share/llama.cpp/models/sub/nested.gguf");
        assert!(resolve_model_path_in(&home, &path.display().to_string()).is_ok());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn refuses_a_path_outside_the_models_directory() {
        let home = fixture("outside");
        let path = home.join("secret.txt");
        assert!(resolve_model_path_in(&home, &path.display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn refuses_traversal_that_contains_the_models_directory_as_text() {
        // This is the case the old substring check would have accepted: the
        // string contains the models directory, but resolves outside it.
        let home = fixture("traversal");
        let raw = format!("{}/.local/share/llama.cpp/models/../../../secret.txt", home.display());
        assert!(resolve_model_path_in(&home, &raw).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn refuses_the_models_directory_itself() {
        let home = fixture("root");
        let path = home.join(".local/share/llama.cpp/models");
        assert!(resolve_model_path_in(&home, &path.display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn refuses_a_path_that_does_not_exist() {
        let home = fixture("missing");
        let path = home.join(".local/share/llama.cpp/models/ghost.gguf");
        assert!(resolve_model_path_in(&home, &path.display().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rename_keeps_the_extension() {
        let source = std::path::Path::new("/m/Qwen3-Coder-30B-IQ4_XS.gguf");
        let target = super::model_rename_target(source, "my-model").unwrap();
        assert_eq!(target, std::path::Path::new("/m/my-model.gguf"));
    }

    #[test]
    fn rename_keeps_a_compound_extension() {
        let source = std::path::Path::new("/m/model.gguf.part");
        let target = super::model_rename_target(source, "half").unwrap();
        assert_eq!(target, std::path::Path::new("/m/half.part"));
    }

    #[test]
    fn rename_without_an_extension_adds_none() {
        let source = std::path::Path::new("/m/plain");
        let target = super::model_rename_target(source, "renamed").unwrap();
        assert_eq!(target, std::path::Path::new("/m/renamed"));
    }

    #[test]
    fn rename_refuses_separators() {
        let source = std::path::Path::new("/m/model.gguf");
        for name in ["../escape", "a/b", "a\\b", ".", "..", "  "] {
            assert!(super::model_rename_target(source, name).is_err(), "should refuse {name:?}");
        }
    }
}
