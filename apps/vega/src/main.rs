use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use libadwaita as adw;
use adw::prelude::*;
use gtk4 as gtk;
use base64::Engine;
use harness_engine::agent::{self, run_with_images, EventSink};
use harness_engine::config::{ConfigBuilder, ProviderSettings};
use harness_engine::feedback::{self, FeedbackEntry};
use harness_engine::plugins::{self, Plugin};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::governor::ModelInfo;
use harness_engine::provider_manager;
use harness_engine::providers;
use harness_engine::registry::{self, Profile};
use harness_engine::session::{self, Session, SessionSummary};
use harness_engine::mcp::{self, McpFailure, McpServer};
use harness_engine::automations::{self, AutomationTask};
use harness_engine::tools::{
    PermissionEffect, PermissionRule, ToolProfile, ToolPolicy, ToolScopes,
};
use harness_engine::workspaces::{self, Workspace};
use harness_gtk::view::{ChatPalette as SharedPalette, ChatView, MessageActions, ToolCard, WorkDetail};
use harness_gtk::app::{
    clear_last_session, html_escape, load_last_session, prompt_text, save_last_session,
};
use harness_gtk::palette::show_command_palette;
use harness_gtk::settings::{apply_font_file, apply_zoom, load_font_file};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
struct RemoteProviderSettings {
    provider: String,
    endpoint: String,
    model: String,
    profile: String,
    stop_local: bool,
}

struct ProfileEntry {
    name: String,
    profile: Profile,
}

fn remote_settings_path() -> PathBuf {
    harness_engine::config_root().join("vega-remote.json")
}

fn remote_spec_for_provider(provider: &str) -> harness_engine::providers::Spec {
    let mut spec = harness_engine::providers::spec(provider)
        .filter(|spec| spec.id != "local")
        .unwrap_or_else(|| harness_engine::providers::spec("custom").expect("custom provider"));
    if spec.id == "custom" {
        spec.id = "vega-custom";
    }
    spec
}

fn remote_provider_spec(settings: &RemoteProviderSettings) -> harness_engine::providers::Spec {
    remote_spec_for_provider(&settings.provider)
}

fn remote_key_present(provider: &str) -> bool {
    let spec = remote_spec_for_provider(provider);
    let explicit = (provider == "custom").then_some("CUSTOM_API_KEY");
    harness_engine::providers::api_key_with(&spec, explicit)
        .ok()
        .flatten()
        .is_some()
}

fn vega_registry_path() -> PathBuf {
    harness_engine::config_root().join("models.json")
}

fn load_vega_profiles() -> Vec<ProfileEntry> {
    let path = vega_registry_path();
    let bundled = serde_json::from_str::<registry::Registry>(include_str!("../../deneb/config/models.json")).ok();
    let registry = registry::load(&path).ok().flatten().or_else(|| bundled.clone());
    let Some(mut registry) = registry else { return Vec::new(); };
    registry::migrate_profile_names(&mut registry);
    if let Some(bundled) = bundled {
        for (name, profile) in bundled.models {
            registry.models.entry(name).or_insert(profile);
        }
    }
    let default = registry.default.clone();
    let mut entries: Vec<_> = registry.models.into_iter()
        .map(|(name, profile)| ProfileEntry { name, profile })
        .collect();
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    entries.sort_by_key(|entry| provider_manager::order_rank(
        &path,
        entry.profile.provider.as_deref().unwrap_or(""),
        &entry.profile.model,
    ));
    if let Some(default) = default {
        if let Some(index) = entries.iter().position(|entry| entry.name == default) {
            entries.rotate_left(index);
        }
    }
    entries
}

fn profile_provider(profile: &Profile) -> providers::Spec {
    providers::profile_spec_with(
        profile,
        providers::spec("custom").expect("custom provider"),
    )
}

fn profile_key(profile: &Profile) -> Option<String> {
    providers::profile_api_key_with(
        profile,
        providers::spec("custom").expect("custom provider"),
    )
}

fn refresh_remote_profile_combo(state: &Rc<RefCell<AppState>>) {
    let (combo, names, selected) = {
        let st = state.borrow();
        (
            st.remote_profile_combo.take(),
            st.profiles.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>(),
            st.remote.profile.clone(),
        )
    };
    if let Some(combo) = combo {
        state.borrow().remote_profile_refreshing.set(true);
        combo.remove_all();
        combo.append(Some(""), "Use compact provider");
        for name in &names {
            combo.append(Some(name), name);
        }
        let selected = if names.iter().any(|name| name == &selected) { selected } else { String::new() };
        state.borrow_mut().remote.profile = selected.clone();
        combo.set_active_id(Some(selected.as_str()));
        state.borrow().remote_profile_refreshing.set(false);
        state.borrow().remote_profile_combo.set(Some(combo));
    }
}

fn apply_remote_runtime_policy(state: &Rc<RefCell<AppState>>) {
    let (stop_local, enabled, busy) = {
        let st = state.borrow();
        (st.remote.stop_local, st.remote_enabled, st.busy)
    };
    if busy {
        return;
    }
    let action = if enabled && stop_local { "stop" } else { "start" };
    std::thread::spawn(move || {
        if let Err(error) = modelctl_json(&[action]) {
            eprintln!("[remote-runtime] could not {action} local llama-server: {error}");
        }
    });
}

fn test_remote_configuration(
    state: &Rc<RefCell<AppState>>,
    profile_name: &str,
    provider: &str,
    endpoint: &str,
    model: &str,
    key: &str,
    status: &gtk::Label,
    button: &gtk::Button,
) {
    if !state.borrow().remote_enabled {
        status.set_text("Enable remote providers before testing a provider.");
        return;
    }
    let profile = if profile_name.trim().is_empty() {
        None
    } else {
        state.borrow().profiles.iter()
            .find(|entry| entry.name == profile_name)
            .map(|entry| entry.profile.clone())
    };
    if !profile_name.trim().is_empty() && profile.is_none() {
        status.set_text("Selected managed profile was not found.");
        return;
    }
    let (spec, endpoint, model, api_key, require_key, temperature) = if let Some(profile) = &profile {
        let spec = profile_provider(profile);
        if spec.id == "local" {
            status.set_text("The selected profile uses the local runtime; test the local service there instead.");
            return;
        }
        (
            spec,
            profile.endpoint.clone().unwrap_or_else(|| spec.endpoint.to_string()),
            profile.model.clone(),
            profile_key(profile),
            spec.key_env.is_some(),
            profile.temperature.unwrap_or_else(|| spec.temperature()),
        )
    } else {
        let spec = remote_spec_for_provider(provider);
        let explicit = (provider == "custom").then_some("CUSTOM_API_KEY");
        let api_key = if key.trim().is_empty() {
            providers::api_key_with(&spec, explicit).ok().flatten()
        } else {
            Some(key.trim().to_string())
        };
        (
            spec,
            if endpoint.trim().is_empty() { spec.endpoint.to_string() } else { endpoint.trim().to_string() },
            if model.trim().is_empty() { spec.model.to_string() } else { model.trim().to_string() },
            api_key,
            spec.key_env.is_some(),
            spec.temperature(),
        )
    };
    let runtime = state.borrow().runtime.clone();
    button.set_sensitive(false);
    status.set_text("Testing provider…");
    let (sender, receiver) = std::sync::mpsc::channel();
    let endpoint_for_spawn = endpoint.clone();
    let model_for_spawn = model.clone();
    runtime.spawn(async move {
        let _ = sender.send(
            providers::test_connection(
                &endpoint_for_spawn,
                &model_for_spawn,
                api_key.as_deref(),
                require_key,
                temperature,
            )
            .await,
        );
    });
    let button = button.clone();
    let status = status.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
        match receiver.try_recv() {
            Ok(Ok(result)) => {
                status.set_text(&format!(
                    "Test passed: {} responded in {} ms · {}",
                    result.model, result.latency_ms, result.message
                ));
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                status.set_text(&format!("Test failed: {error:#}"));
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                status.set_text("Provider test stopped.");
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
        }
    });
    let _ = spec;
}

fn load_remote_settings() -> RemoteProviderSettings {
    let value = std::fs::read_to_string(remote_settings_path())
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let provider = value
        .get("provider")
        .and_then(serde_json::Value::as_str)
        .filter(|provider| {
            harness_engine::providers::spec(provider)
                .map(|spec| spec.id != "local")
                .unwrap_or(false)
        })
        .unwrap_or("deepseek")
        .to_string();
    RemoteProviderSettings {
        provider,
        endpoint: value.get("endpoint").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
        model: value.get("model").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
        profile: value.get("profile").and_then(serde_json::Value::as_str).unwrap_or("").to_string(),
        stop_local: value.get("stop_local").and_then(serde_json::Value::as_bool).unwrap_or(false),
    }
}

fn save_remote_settings(settings: &RemoteProviderSettings) -> std::io::Result<()> {
    let path = remote_settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(
        &temp,
        serde_json::to_string_pretty(&serde_json::json!({
            "provider": settings.provider,
            "endpoint": settings.endpoint,
            "model": settings.model,
            "profile": settings.profile,
            "stop_local": settings.stop_local,
        }))? + "\n",
    )?;
    std::fs::rename(temp, path)?;
    Ok(())
}

enum UiEvent {
    Session(String),
    Token(String),
    Reasoning(String),
    ToolCall { name: String, arguments: String },
    ToolResult(String),
    Subagent { task_id: String, state: String, detail: String },
    LoopDiagnostic { kind: String, detail: String },
    ContextRequest {
        session: String,
        required: usize,
        current_limit: usize,
        responder: std::sync::mpsc::SyncSender<Option<usize>>,
    },
    Approval { request: ApprovalRequest, responder: oneshot::Sender<bool> },
    ModelReady(String),
    ModelFailed(String),
    Done,
    Error(String),
}

#[derive(Clone)]
struct SubagentInfo {
    task_id: String,
    state: String,
    detail: String,
}

#[derive(Clone)]
struct LoopDiagnostic {
    kind: String,
    detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemoryProfile {
    Default,
    Long,
}

struct Sink(UnboundedSender<UiEvent>);
impl EventSink for Sink {
    fn session(&mut self, id: &str) { let _ = self.0.send(UiEvent::Session(id.to_string())); }
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn reasoning(&mut self, text: &str) { let _ = self.0.send(UiEvent::Reasoning(text.to_string())); }
    fn tool_call(&mut self, name: &str, arguments: &str) { let _ = self.0.send(UiEvent::ToolCall { name: name.to_string(), arguments: arguments.to_string() }); }
    fn tool_result(&mut self, result: &str) { let _ = self.0.send(UiEvent::ToolResult(result.to_string())); }
    fn loop_detected(&mut self, kind: &str, detail: &str) {
        let _ = self.0.send(UiEvent::LoopDiagnostic {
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
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        if self
            .0
            .send(UiEvent::ContextRequest {
                session: session.to_string(),
                required,
                current_limit,
                responder: sender,
            })
            .is_err()
        {
            return None;
        }
        receiver.recv_timeout(Duration::from_secs(180)).ok().flatten()
    }
    fn subagent(&mut self, task_id: &str, state: &str, detail: &str) {
        let _ = self.0.send(UiEvent::Subagent {
            task_id: task_id.to_string(),
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

struct UiApprover {
    tx: UnboundedSender<UiEvent>,
    auto: Arc<AtomicBool>,
}
#[async_trait::async_trait]
impl Approver for UiApprover {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        if !harness_engine::permissions::prompt_permissions_enabled()
            || self.auto.load(Ordering::SeqCst) {
            return true;
        }
        let (responder, receiver) = oneshot::channel();
        if self.tx.send(UiEvent::Approval { request: request.clone(), responder }).is_err() { return false; }
        receiver.await.unwrap_or(false)
    }
}

struct AppState {
    runtime: Arc<Runtime>,
    data: PathBuf,
    base: PathBuf,
    workspace: PathBuf,
    workspace_id: String,
    workspaces: Vec<Workspace>,
    open_workspaces: Vec<String>,
    composer_height: i32,
    theme: Theme,
    /// Id of the active custom scheme, when `theme` is `Theme::Custom`.
    custom_theme: Option<String>,
    interface_settings: gtk::gio::Settings,
    theme_watchers_installed: Cell<bool>,
    endpoint: String,
    model: String,
    model_pending: bool,
    remote: RemoteProviderSettings,
    remote_enabled: bool,
    profiles: Vec<ProfileEntry>,
    remote_profile_combo: Cell<Option<gtk::ComboBoxText>>,
    remote_profile_refreshing: Cell<bool>,
    session: Option<String>,
    sessions: Vec<SessionSummary>,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tx: UnboundedSender<UiEvent>,
    busy: bool,
    tool_rows: Vec<ToolCard>,
    pending: Option<(ApprovalRequest, oneshot::Sender<bool>)>,
    approval_session: bool,
    /// Per-run gate used by the approver once the user chooses Until done.
    approval_auto: Option<Arc<AtomicBool>>,
    reasoning_row: Option<(gtk::Expander, gtk::Label)>,
    /// The most recent loop-guard report, shown through the diagnostics button.
    loop_diagnostic: Option<LoopDiagnostic>,
    /// Banner above the chat that appears when the loop guard trips.
    loop_banner: Option<adw::Banner>,
    /// The memory profile currently active for the local model service.
    memory_profile: MemoryProfile,
    /// The chat that owns the active long-context profile.
    memory_profile_session: Option<String>,
    memory_profile_switching: bool,
    /// How much of the agent's work to show, matching Altair.
    work_detail: WorkDetail,
    /// Whether tool-call cards are shown in the chat. Off by default in Vega.
    show_tool_calls: bool,
    /// When to collapse the work block: "completion" or "next".
    collapse_work: String,
    /// Where the work settings are persisted.
    work_file: PathBuf,
    response_start: Option<gtk::TextMark>,
    response_text: String,
    mcp_path: PathBuf,
    mcp_servers: Arc<Vec<Arc<McpServer>>>,
    mcp_failures: Vec<McpFailure>,
    tasks: Vec<AutomationTask>,
    search: String,
    search_hits: HashMap<String, String>,
    search_key: String,
    search_pending_key: String,
    search_generation: u64,
    searching: bool,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<tokio::task::JoinHandle<()>>,
    selected: HashSet<String>,
    plugins: Arc<Vec<Plugin>>,
    skills: Vec<(String, String)>,
    disabled_skills: HashSet<String>,
    disabled_plugins: HashSet<String>,
    disabled_file: PathBuf,
    orchestrator: bool,
    plan_mode: bool,
    teamwork: bool,
    web_research: bool,
    documents: bool,
    reasoning_effort: String,
    tool_profile: String,
    permission_mode: String,
    /// Non-Full permission, persisted across launches.
    permission_saved: String,
    agent_file: PathBuf,
    /// Text files staged for the next message.
    attachments: Vec<(String, String)>,
    /// Image data URLs staged for the next message.
    images: Vec<(String, String)>,
    subagents: Vec<SubagentInfo>,
}

/// Whether a GGUF is shard 2 or later of a split model.
///
/// llama.cpp names the shards of a split model `NAME-00001-of-000NN.gguf` and
/// discovers the rest by that convention, so shard 1 already represents the
/// whole model. Listing the others offers the user a file that cannot load.
fn is_later_shard(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    let Some(stem) = name.strip_suffix(".gguf") else { return false };
    split_shard_index(stem).map(|index| index != 1).unwrap_or(false)
}

/// Parses the shard index out of `NAME-00001-of-00002`.
fn split_shard_index(stem: &str) -> Option<u32> {
    let (head, tail) = stem.rsplit_once("-of-")?;
    if tail.len() != 5 || !tail.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (prefix, index) = head.rsplit_once('-')?;
    if prefix.is_empty() || index.len() != 5 {
        return None;
    }
    if !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    index.parse::<u32>().ok()
}

fn collect_models(dir: &Path, models: &mut Vec<PathBuf>, vocab: &mut Vec<PathBuf>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_models(&path, models, vocab, depth + 1);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("gguf") {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if name.starts_with("mmproj") {
            continue;
        }
        if name.starts_with("ggml-vocab") || name.contains("vocab") {
            vocab.push(path);
        } else if is_later_shard(&path) {
            continue;
        } else {
            models.push(path);
        }
    }
}

fn is_active_model(current: &str, path: &Path) -> bool {
    let current = current.trim();
    if current.is_empty() {
        return false;
    }
    path.to_string_lossy() == current
        || path.file_name().map(|value| value.to_string_lossy().to_string()).as_deref() == Some(current)
        || path.file_stem().map(|value| value.to_string_lossy().to_string()).as_deref() == Some(current)
}

fn switch_model(
    panel: &adw::Window,
    status: &gtk::Label,
    state: &Rc<RefCell<AppState>>,
    refresh: &gtk::Button,
    path: PathBuf,
) {
    if state.borrow().memory_profile == MemoryProfile::Long {
        let _ = write_memory_profile("", MemoryProfile::Default);
        let mut st = state.borrow_mut();
        st.memory_profile = MemoryProfile::Default;
        st.memory_profile_session = None;
        st.memory_profile_switching = false;
    }
    let wait_dialog = adw::MessageDialog::new(
        Some(panel),
        Some("Switching model"),
        Some("llama-server is restarting. This dialog closes in 8 seconds; the model may take longer to load."),
    );
    wait_dialog.add_response("close", "Close");
    wait_dialog.present();
    let wait_auto_close = wait_dialog.clone();
    gtk::glib::timeout_add_local_once(Duration::from_secs(8), move || wait_auto_close.close());

    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let alias = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    status.set_text(&format!("Switching to {alias}… waiting for llama-server"));
    let modelctl = home.join(".local/bin/sirius-harness-modelctl");
    let path_string = path.to_string_lossy().to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let output = if modelctl.is_file() {
            std::process::Command::new(&modelctl).args(["select", &path_string]).output()
        } else {
            std::process::Command::new("systemctl").args(["--user", "restart", "llama-server"]).output()
        };
        let result = match output {
            Ok(result) if result.status.success() => Ok(()),
            Ok(result) => Err(String::from_utf8_lossy(&result.stderr).trim().to_string()),
            Err(error) => Err(error.to_string()),
        };
        let _ = sender.send(result);
    });

    let state_poll = state.clone();
    let status_poll = status.clone();
    let panel_poll = panel.clone();
    let wait_poll = wait_dialog.clone();
    let refresh_poll = refresh.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
        match receiver.try_recv() {
            Ok(Ok(())) => {
                state_poll.borrow_mut().model = alias.clone();
                status_poll.set_text(&format!("Switched to {alias}"));
                wait_poll.close();
                panel_poll.close();
                refresh_poll.emit_clicked();
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                let message = if error.is_empty() { "llama-server did not restart".to_string() } else { error };
                status_poll.set_text(&format!("Switch failed: {message}"));
                wait_poll.close();
                let dialog = adw::MessageDialog::new(Some(&panel_poll), Some("Model switch failed"), Some(&message));
                dialog.add_response("close", "Close");
                dialog.present();
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk::glib::ControlFlow::Break,
        }
    });
}

fn input_text(view: &sourceview5::View) -> String {
    let buffer = view.buffer();
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string()
}

fn input_clear(view: &sourceview5::View) {
    view.buffer().set_text("");
}

fn attachments_summary(state: &Rc<RefCell<AppState>>) -> String {
    let st = state.borrow();
    let mut parts = Vec::new();
    for (name, _) in &st.attachments {
        parts.push(format!("📄 {name}"));
    }
    for (name, _) in &st.images {
        parts.push(format!("🖼 {name}"));
    }
    parts.join("   ")
}

fn selected_model_projector() -> Option<String> {
    let value = std::fs::read_to_string(
        harness_engine::config_home().join("sirius-harness/selected-model.json"),
    )
    .ok()
    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())?;
    value
        .get("mmproj")
        .and_then(|projector| projector.as_str())
        .map(str::trim)
        .filter(|projector| !projector.is_empty())
        .map(str::to_string)
}

fn refresh_workspace_tabs(
    state: &Rc<RefCell<AppState>>,
    tabs: &gtk::Box,
    combo: &gtk::ComboBoxText,
) {
    let (open, workspaces, active) = {
        let st = state.borrow();
        (st.open_workspaces.clone(), st.workspaces.clone(), st.workspace_id.clone())
    };
    let can_close = open.len() > 1;
    while let Some(child) = tabs.first_child() {
        tabs.remove(&child);
    }
    for id in open {
        let name = workspaces
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.name.clone())
            .unwrap_or_else(|| id.clone());
        let tab = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tab.add_css_class("vega-workspace-tab");
        if id == active {
            tab.add_css_class("active");
        }
        let select = gtk::Button::with_label(&name);
        select.add_css_class("flat");
        select.set_tooltip_text(Some(&workspaces.iter().find(|item| item.id == id).map(|item| item.path.clone()).unwrap_or_default()));
        let combo_select = combo.clone();
        let id_select = id.clone();
        select.connect_clicked(move |_| {
            combo_select.set_active_id(Some(&id_select));
        });
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.set_visible(can_close);
        close.set_tooltip_text(Some("Close workspace tab"));
        let state_close = state.clone();
        let combo_close = combo.clone();
        let tabs_close = tabs.clone();
        let id_close = id.clone();
        close.connect_clicked(move |_| {
            let switch_to = {
                let mut st = state_close.borrow_mut();
                let Some(index) = st.open_workspaces.iter().position(|item| item == &id_close) else {
                    return;
                };
                if st.open_workspaces.len() <= 1 {
                    return;
                }
                st.open_workspaces.remove(index);
                if st.workspace_id == id_close {
                    let next_index = index.saturating_sub(1);
                    st.open_workspaces
                        .get(next_index)
                        .cloned()
                        .or_else(|| st.open_workspaces.first().cloned())
                } else {
                    None
                }
            };
            if let Some(next_id) = switch_to {
                combo_close.set_active_id(Some(&next_id));
            } else {
                refresh_workspace_tabs(&state_close, &tabs_close, &combo_close);
                save_work_settings(&state_close);
            }
        });
        tab.append(&select);
        tab.append(&close);
        tabs.append(&tab);
    }
}

fn refresh_sessions(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    let (sessions, selected, query, workspace_id, hits, searching) = {
        let st = state.borrow();
        (
            st.sessions.clone(),
            st.selected.clone(),
            st.search.trim().to_lowercase(),
            st.workspace_id.clone(),
            st.search_hits.clone(),
            st.searching,
        )
    };
    let select_state = state.clone();
    harness_gtk::sessions::fill_session_list(
        list,
        &sessions,
        &selected,
        &workspace_id,
        &query,
        &hits,
        searching,
        harness_gtk::sessions::SessionListOptions::default(),
        move |id, checked| {
            let mut st = select_state.borrow_mut();
            if checked {
                st.selected.insert(id.to_string());
            } else {
                st.selected.remove(id);
            }
        },
    );
    maybe_start_session_search(state, list);
}

fn session_search_key(state: &AppState) -> String {
    let mut key = format!("{}|{}", state.search.trim().to_lowercase(), state.workspace_id);
    for summary in &state.sessions {
        key.push_str(&format!(
            "\n{}|{}|{}|{}",
            summary.id, summary.updated_at, summary.pinned, summary.workspace
        ));
    }
    key
}

fn message_snippet(content: &str, needle: &str) -> Option<String> {
    let lower = content.to_lowercase();
    let index = lower.find(needle)?;
    let start = lower[..index]
        .char_indices()
        .rev()
        .nth(60)
        .map(|(offset, _)| offset)
        .unwrap_or(0);
    let end = (index + needle.len() + 80).min(content.len());
    let mut start = start.min(end);
    while start > 0 && !content.is_char_boundary(start) { start -= 1; }
    let mut end = end;
    while end > start && !content.is_char_boundary(end) { end -= 1; }
    Some(content[start..end].replace('\n', " "))
}

fn search_session_messages(runtime: &Runtime, data: &Path, query: &str, workspace_id: &str) -> Vec<(String, String)> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() { return Vec::new(); }
    let Ok((sessions, _)) = runtime.block_on(session::list_sessions(data)) else { return Vec::new() };
    let mut hits = Vec::new();
    for summary in sessions {
        let in_workspace = summary.pinned
            || summary.workspace == workspace_id
            || (workspace_id == "home" && summary.workspace.is_empty());
        if !in_workspace { continue; }
        let Ok(session) = runtime.block_on(Session::open(data, &summary.id)) else { continue; };
        let Ok(messages) = runtime.block_on(session.load_messages()) else { continue; };
        if let Some(snippet) = messages.iter().find_map(|message| {
            message.content.as_deref().and_then(|content| message_snippet(content, &needle))
        }) {
            hits.push((summary.id, snippet));
            if hits.len() >= 50 { break; }
        }
    }
    hits
}

fn maybe_start_session_search(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    let (runtime, data, query, workspace_id, key, generation) = {
        let mut st = state.borrow_mut();
        let query = st.search.trim().to_string();
        if query.is_empty() {
            if st.searching || !st.search_hits.is_empty() || !st.search_key.is_empty() || !st.search_pending_key.is_empty() {
                st.search_hits.clear();
                st.search_key.clear();
                st.search_pending_key.clear();
                st.searching = false;
                st.search_generation = st.search_generation.wrapping_add(1);
            }
            return;
        }
        let key = session_search_key(&st);
        if st.search_key == key || st.search_pending_key == key { return; }
        st.search_generation = st.search_generation.wrapping_add(1);
        let generation = st.search_generation;
        st.search_pending_key = key.clone();
        st.searching = true;
        st.search_hits.clear();
        (st.runtime.clone(), st.data.clone(), query, st.workspace_id.clone(), key, generation)
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let hits = search_session_messages(&runtime, &data, &query, &workspace_id);
        let _ = sender.send(hits);
    });
    let state_idle = state.clone();
    let list_idle = list.clone();
    gtk::glib::idle_add_local_once(move || refresh_sessions(&state_idle, &list_idle));
    let state_poll = state.clone();
    let list_poll = list.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
        match receiver.try_recv() {
            Ok(hits) => {
                {
                    let mut st = state_poll.borrow_mut();
                    if st.search_generation != generation { return gtk::glib::ControlFlow::Break; }
                    st.search_hits = hits.into_iter().collect();
                    st.search_key = key.clone();
                    st.search_pending_key.clear();
                    st.searching = false;
                }
                refresh_sessions(&state_poll, &list_poll);
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                {
                    let mut st = state_poll.borrow_mut();
                    if st.search_generation == generation {
                        st.search_pending_key.clear();
                        st.searching = false;
                    }
                }
                refresh_sessions(&state_poll, &list_poll);
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme { System, Light, Dark, Sepia, SolarizedLight, Xterm, Dracula, Nord, CatppuccinFrappe, Everblush, Horizon, IrBlack, Custom }

struct ChatPalette {
    user_bg: &'static str,
    agent_bg: &'static str,
    inline_bg: &'static str,
    inline_fg: &'static str,
    code_bg: &'static str,
    code_fg: &'static str,
    heading_fg: &'static str,
    bold_fg: &'static str,
    link_fg: &'static str,
    role_fg: &'static str,
}

fn chat_palette(theme: Theme) -> ChatPalette {
    match theme {
        Theme::SolarizedLight => ChatPalette {
            user_bg: "#F6EFDC", agent_bg: "#FFFFFF", inline_bg: "#FEF7EB", inline_fg: "#1f1f1f",
            code_bg: "#FFFFFF", code_fg: "#268BD2", heading_fg: "#1f1f1f", bold_fg: "#3A4A50", link_fg: "#268BD2", role_fg: "#657B83",
        },
        Theme::Xterm => ChatPalette {
            user_bg: "#1A1A1A", agent_bg: "#000000", inline_bg: "#121200", inline_fg: "#FFFF00",
            code_bg: "#050505", code_fg: "#00FFFF", heading_fg: "#FFFF00", bold_fg: "#FFFF00", link_fg: "#5C5CFF", role_fg: "#B0B0B0",
        },
        Theme::Dracula => ChatPalette {
            user_bg: "#44475A", agent_bg: "#282A36", inline_bg: "#323443", inline_fg: "#F8F8F2",
            code_bg: "#1E1F29", code_fg: "#8BE9FD", heading_fg: "#BD93F9", bold_fg: "#BD93F9", link_fg: "#8BE9FD", role_fg: "#6272A4",
        },
        Theme::Nord => ChatPalette {
            user_bg: "#434C5E", agent_bg: "#2E3440", inline_bg: "#333946", inline_fg: "#D8DEE9",
            code_bg: "#2E3440", code_fg: "#8FBCBB", heading_fg: "#88C0D0", bold_fg: "#88C0D0", link_fg: "#88C0D0", role_fg: "#7B88A1",
        },
        Theme::CatppuccinFrappe => ChatPalette {
            user_bg: "#414559", agent_bg: "#303446", inline_bg: "#2E3142", inline_fg: "#C6D0F5",
            code_bg: "#292C3C", code_fg: "#8CAAEE", heading_fg: "#CA9EE6", bold_fg: "#CA9EE6", link_fg: "#8CAAEE", role_fg: "#838BA7",
        },
        Theme::Everblush => ChatPalette {
            user_bg: "#2A3134", agent_bg: "#141B1E", inline_bg: "#161D20", inline_fg: "#DADADA",
            code_bg: "#1B2225", code_fg: "#67B0E8", heading_fg: "#8CCF7E", bold_fg: "#8CCF7E", link_fg: "#67B0E8", role_fg: "#7A8487",
        },
        Theme::Horizon => ChatPalette {
            user_bg: "#2E303E", agent_bg: "#1C1E26", inline_bg: "#1A1B22", inline_fg: "#D5D8DA",
            code_bg: "#16161C", code_fg: "#26BBD9", heading_fg: "#E95678", bold_fg: "#E95678", link_fg: "#26BBD9", role_fg: "#6C6F93",
        },
        Theme::IrBlack => ChatPalette {
            user_bg: "#1A1A1A", agent_bg: "#000000", inline_bg: "#000000", inline_fg: "#F1F1F1",
            code_bg: "#000000", code_fg: "#A8FF60", heading_fg: "#96CBFE", bold_fg: "#96CBFE", link_fg: "#96CBFE", role_fg: "#8A8A8A",
        },
        Theme::Sepia => ChatPalette {
            user_bg: "#EFE2C8", agent_bg: "#FFFAF0", inline_bg: "#FBF3E4", inline_fg: "#3b2f2f",
            code_bg: "#FFFAF0", code_fg: "#8A5A00", heading_fg: "#3b2f2f", bold_fg: "#3b2f2f", link_fg: "#8A5A00", role_fg: "#6b5a45",
        },
        Theme::Dark => ChatPalette {
            user_bg: "#2B3036", agent_bg: "#1E1E1E", inline_bg: "#282A2D", inline_fg: "#F0F0F0",
            code_bg: "#141414", code_fg: "#9CDCFE", heading_fg: "#F5F5F5", bold_fg: "#F5F5F5", link_fg: "#6EA8FE", role_fg: "#AAAAAA",
        },
        // A custom scheme overrides these in `custom_chat_palette`; the
        // fallback keeps the view readable if the scheme omits a colour.
        Theme::System | Theme::Light | Theme::Custom => ChatPalette {
            user_bg: "#EEF2F7", agent_bg: "#FFFFFF", inline_bg: "#FFFAF1", inline_fg: "#1f1f1f",
            code_bg: "#FFFFFF", code_fg: "#005CC5", heading_fg: "#1f1f1f", bold_fg: "#1f1f1f", link_fg: "#0969DA", role_fg: "#6B6B6B",
        },
    }
}

thread_local! {
    static CHAT_THEME: std::cell::Cell<Theme> = const { std::cell::Cell::new(Theme::System) };
    static CHAT_VIEWS: RefCell<Vec<ChatView>> = const { RefCell::new(Vec::new()) };
}

fn shared_palette(theme: Theme) -> SharedPalette {
    let palette = chat_palette(theme);
    SharedPalette {
        role_fg: palette.role_fg.into(),
        user_bg: palette.user_bg.into(),
        agent_bg: palette.agent_bg.into(),
        heading_fg: palette.heading_fg.into(),
        // Vega's Solarized Light is the same palette as Altair's Golden Sand,
        // so it takes the same darker bold.
        bold_fg: if matches!(theme, Theme::SolarizedLight) { "#3A4A50" } else { palette.heading_fg }.into(),
        code_fg: palette.code_fg.into(),
        code_bg: palette.code_bg.into(),
        inline_fg: palette.inline_fg.into(),
        inline_bg: palette.inline_bg.into(),
        link_fg: palette.link_fg.into(),
    }
}

fn register_chat_view(view: &ChatView) {
    CHAT_VIEWS.with(|views| {
        let mut views = views.borrow_mut();
        if !views.iter().any(|existing| existing.text.buffer() == view.text.buffer()) { views.push(view.clone()); }
    });
}

fn apply_chat_palette(theme: Theme, home: &Path, custom_id: Option<&str>) {
    CHAT_THEME.with(|current| current.set(theme));
    let base = shared_palette(theme);
    let palette = match (theme, custom_id) {
        (Theme::Custom, Some(id)) => custom_chat_palette(home, id, base),
        _ => base,
    };
    CHAT_VIEWS.with(|views| {
        for view in views.borrow().iter() { view.apply_palette(palette.clone()); }
    });
}

fn apply_show_tool_calls(show: bool) {
    CHAT_VIEWS.with(|views| {
        for view in views.borrow().iter() {
            view.set_show_tool_calls(show);
        }
    });
}

fn apply_work_detail(detail: WorkDetail) {
    CHAT_VIEWS.with(|views| {
        for view in views.borrow().iter() {
            view.set_work_detail(detail);
        }
    });
}

fn theme_css(theme: Theme) -> Option<&'static str> {
    match theme {
        Theme::System | Theme::Light | Theme::Dark => None,
        Theme::SolarizedLight => Some("window, .background, headerbar { background-color: #F8E7B7; color: #586E75; } #chat-area, #chat-area scrolledwindow, #chat-area viewport { background-color: #F8E7B7; color: #586E75; } #chat-area textview, #chat-area textview text { background-color: #FFFFFF; } entry { background-color: #F6EFDC; color: #586E75; border-color: #93A1A1; } label.dim-label { color: #657B83; }"),
        Theme::Xterm => Some("window, .background { background-color: #000000; color: #E5E5E5; } headerbar { background-color: #111111; color: #F5F5F5; } #chat-area, #chat-area scrolledwindow, #chat-area viewport { background-color: #000000; color: #E5E5E5; } #chat-area textview, #chat-area textview text { background-color: #000000; } entry { background-color: #111111; color: #F5F5F5; border-color: #555555; } label.dim-label { color: #AAAAAA; }"),
        Theme::Dracula => Some("window, .background { background-color: #282A36; color: #F8F8F2; } headerbar { background-color: #21222C; color: #F8F8F2; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #282A36; color: #F8F8F2; } entry { background-color: #1E1F29; color: #F8F8F2; border-color: #6272A4; } label.dim-label { color: #6272A4; }"),
        Theme::Nord => Some("window, .background { background-color: #2E3440; color: #D8DEE9; } headerbar { background-color: #3B4252; color: #D8DEE9; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #2E3440; color: #D8DEE9; } entry { background-color: #2E3440; color: #D8DEE9; border-color: #4C566A; } label.dim-label { color: #7B88A1; }"),
        Theme::CatppuccinFrappe => Some("window, .background { background-color: #303446; color: #C6D0F5; } headerbar { background-color: #292C3C; color: #C6D0F5; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #303446; color: #C6D0F5; } entry { background-color: #292C3C; color: #C6D0F5; border-color: #51576D; } label.dim-label { color: #838BA7; }"),
        Theme::Everblush => Some("window, .background { background-color: #141B1E; color: #DADADA; } headerbar { background-color: #232A2D; color: #DADADA; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #141B1E; color: #DADADA; } entry { background-color: #1B2225; color: #DADADA; border-color: #3D4548; } label.dim-label { color: #7A8487; }"),
        Theme::Horizon => Some("window, .background { background-color: #1C1E26; color: #D5D8DA; } headerbar { background-color: #232530; color: #D5D8DA; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #1C1E26; color: #D5D8DA; } entry { background-color: #16161C; color: #D5D8DA; border-color: #3B3E52; } label.dim-label { color: #6C6F93; }"),
        Theme::IrBlack => Some("window, .background { background-color: #000000; color: #F1F1F1; } headerbar { background-color: #0A0A0A; color: #F1F1F1; } #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text { background-color: #000000; color: #F1F1F1; } entry { background-color: #000000; color: #F1F1F1; border-color: #333333; } label.dim-label { color: #8A8A8A; }"),
        Theme::Sepia => Some("window { background-color: #f4ecd8; color: #3b2f2f; } headerbar { background-color: #e8dcc0; } textview, text { background-color: #f4ecd8; color: #3b2f2f; } entry { background-color: #fffaf0; color: #3b2f2f; }"),
        // A custom scheme carries its own colours; see `custom_theme_css`.
        Theme::Custom => None,
    }
}

struct BundledTheme {
    name: &'static str,
    light: Option<&'static str>,
    dark: &'static str,
}

const BUNDLED_THEMES: &[BundledTheme] = &[
    BundledTheme {
        name: "Sweet",
        light: Some(include_str!("../themes/libadwaita/Sweet/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar-Blue/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-mars",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-mars/dark.css"),
    },
    BundledTheme {
        name: "Space-dark",
        light: Some(include_str!("../themes/libadwaita/Space-dark/light.css")),
        dark: include_str!("../themes/libadwaita/Space-dark/dark.css"),
    },
];

fn theme_overlay_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        gtk::glib::user_data_dir().join("themes"),
        gtk::glib::home_dir().join(".themes"),
    ];
    dirs.extend(
        gtk::glib::system_data_dirs()
            .into_iter()
            .map(|directory| directory.join("themes")),
    );
    dirs
}

fn safe_theme_name(theme_name: &str) -> bool {
    !theme_name.is_empty()
        && theme_name != "."
        && theme_name != ".."
        && !theme_name.contains('/')
}

fn find_theme_directory_overlay_in(
    theme_dirs: &[PathBuf],
    theme_name: &str,
    dark: bool,
) -> Option<PathBuf> {
    if !safe_theme_name(theme_name) {
        return None;
    }
    let preferred = if dark { "dark.css" } else { "light.css" };
    let fallback = if dark { "light.css" } else { "dark.css" };
    for theme_root in theme_dirs {
        let overlay_dir = theme_root.join(theme_name).join("libadwaita");
        for filename in [preferred, fallback] {
            let path = overlay_dir.join(filename);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn bundled_theme(theme_name: &str, dark: bool) -> Option<&'static str> {
    let theme = BUNDLED_THEMES
        .iter()
        .find(|theme| theme.name == theme_name)?;
    if dark {
        Some(theme.dark)
    } else if let Some(light) = theme.light {
        Some(light)
    } else {
        Some(theme.dark)
    }
}

fn system_theme_overlay(theme_name: &str, dark: bool) -> Option<String> {
    if let Some(path) =
        find_theme_directory_overlay_in(&theme_overlay_dirs(), theme_name, dark)
    {
        if let Ok(css) = std::fs::read_to_string(path) {
            return Some(css);
        }
    }
    bundled_theme(theme_name, dark).map(str::to_string)
}

/// Directory holding this app's custom colour schemes.
fn custom_styles_dir(home: &Path) -> PathBuf {
    harness_gtk::scheme::styles_dir(home, "vega")
}

/// Build the window CSS for a custom scheme.
fn custom_theme_css(home: &Path, id: &str) -> Option<String> {
    let dir = custom_styles_dir(home);
    let colors = harness_gtk::scheme::scheme_colors(&dir, id)?;
    let bg = colors.text_bg.clone()?;
    let fg = colors.text_fg.clone()?;
    let selection = colors.selection_bg.clone().unwrap_or_else(|| fg.clone());
    let mut css = format!(
        "window, .background, headerbar {{ background-color:{bg}; color:{fg}; }} \
         #chat-area, #chat-area scrolledwindow, #chat-area viewport, #chat-area textview, #chat-area textview text {{ background-color:{bg}; color:{fg}; }} \
         entry {{ background-color:{bg}; color:{fg}; border-color:{selection}; }} \
         selection {{ background-color:{selection}; }}"
    );
    if let Some(dim) = colors.role_fg.clone() {
        css.push_str(&format!(" label.dim-label {{ color:{dim}; }}"));
    }
    Some(css)
}

/// Map a custom scheme onto the chat palette, falling back to `base`.
fn custom_chat_palette(home: &Path, id: &str, base: SharedPalette) -> SharedPalette {
    let dir = custom_styles_dir(home);
    let Some(colors) = harness_gtk::scheme::scheme_colors(&dir, id) else { return base };
    let pick = |value: Option<String>, fallback: String| value.unwrap_or(fallback);
    SharedPalette {
        role_fg: pick(colors.role_fg, base.role_fg),
        user_bg: pick(colors.inline_bg.clone(), base.user_bg),
        agent_bg: pick(colors.text_bg.clone(), base.agent_bg),
        heading_fg: pick(colors.heading_fg, base.heading_fg),
        bold_fg: pick(colors.bold_fg, base.bold_fg),
        code_fg: pick(colors.code_fg, base.code_fg),
        code_bg: pick(colors.code_bg, base.code_bg),
        inline_fg: pick(colors.inline_fg, base.inline_fg),
        inline_bg: pick(colors.inline_bg, base.inline_bg),
        link_fg: pick(colors.link_fg, base.link_fg),
    }
}

fn apply_theme(
    theme: Theme,
    provider: &Rc<RefCell<Option<gtk::CssProvider>>>,
    home: &Path,
    custom_id: Option<&str>,
    interface_settings: &gtk::gio::Settings,
) {
    let manager = adw::StyleManager::default();
    let system_dark = manager.is_dark();
    let palette_theme = match theme {
        Theme::System if system_dark => Theme::Dark,
        _ => theme,
    };
    apply_chat_palette(palette_theme, home, custom_id);
    let display = gtk::gdk::Display::default();
    if let Some(display) = &display {
        if let Some(old) = provider.borrow_mut().take() {
            gtk::style_context_remove_provider_for_display(display, &old);
        }
    }
    match theme {
        Theme::System => { manager.set_color_scheme(adw::ColorScheme::Default); }
        Theme::Light | Theme::Sepia | Theme::SolarizedLight => { manager.set_color_scheme(adw::ColorScheme::ForceLight); }
        Theme::Dark | Theme::Xterm | Theme::Dracula | Theme::Nord | Theme::CatppuccinFrappe | Theme::Everblush | Theme::Horizon | Theme::IrBlack => { manager.set_color_scheme(adw::ColorScheme::ForceDark); }
        Theme::Custom => {
            let dark = custom_id
                .map(|id| harness_gtk::scheme::is_dark(&custom_styles_dir(home), id))
                .unwrap_or(false);
            manager.set_color_scheme(if dark { adw::ColorScheme::ForceDark } else { adw::ColorScheme::ForceLight });
        }
    }
    let css = match theme {
        Theme::System => {
            let theme_name = interface_settings.string("gtk-theme");
            system_theme_overlay(&theme_name, system_dark)
        }
        Theme::Custom => custom_id.and_then(|id| custom_theme_css(home, id)),
        _ => theme_css(theme).map(str::to_string),
    };
    if let (Some(css), Some(display)) = (css, display) {
        let css_provider = gtk::CssProvider::new();
        css_provider.load_from_data(&css);
        gtk::style_context_add_provider_for_display(&display, &css_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        *provider.borrow_mut() = Some(css_provider);
    }
}

fn apply_theme_for_state(
    state: &Rc<RefCell<AppState>>,
    provider: &Rc<RefCell<Option<gtk::CssProvider>>>,
    home: &Path,
) {
    let st = state.borrow();
    apply_theme(
        st.theme,
        provider,
        home,
        st.custom_theme.as_deref(),
        &st.interface_settings,
    );
}

fn install_theme_watchers(
    state: &Rc<RefCell<AppState>>,
    provider: &Rc<RefCell<Option<gtk::CssProvider>>>,
    home: &Path,
) {
    if state.borrow().theme_watchers_installed.replace(true) {
        return;
    }
    let weak = Rc::downgrade(state);
    let provider_theme = provider.clone();
    let home_theme = home.to_path_buf();
    state
        .borrow()
        .interface_settings
        .connect_changed(Some("gtk-theme"), move |_, _| {
            if let Some(state) = weak.upgrade() {
                if state.borrow().theme == Theme::System {
                    apply_theme_for_state(&state, &provider_theme, &home_theme);
                }
            }
        });
    let weak = Rc::downgrade(state);
    let provider_dark = provider.clone();
    let home_dark = home.to_path_buf();
    adw::StyleManager::default().connect_dark_notify(move |_| {
        if let Some(state) = weak.upgrade() {
            if state.borrow().theme == Theme::System {
                apply_theme_for_state(&state, &provider_dark, &home_dark);
            }
        }
    });
}

fn selected_session_ids(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) -> Vec<String> {
    let selected: Vec<String> = state.borrow().selected.iter().cloned().collect();
    if !selected.is_empty() { return selected; }
    let selected_rows: Vec<String> = list.selected_rows().iter().map(|row| row.widget_name().to_string()).collect();
    if !selected_rows.is_empty() { return selected_rows; }
    state.borrow().session.iter().cloned().collect()
}

fn verify_mcp_server(
    button: &gtk::Button,
    status: &gtk::Label,
    server: Arc<McpServer>,
    state: &Rc<RefCell<AppState>>,
) {
    let runtime = state.borrow().runtime.clone();
    button.set_sensitive(false);
    status.set_text("Verifying…");
    let (sender, receiver) = std::sync::mpsc::channel();
    runtime.spawn(async move {
        let _ = sender.send(server.verify().await);
    });
    let button = button.clone();
    let status = status.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
        match receiver.try_recv() {
            Ok(Ok(tools)) => {
                status.set_text(&format!("verified · {} tools", tools.len()));
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                status.set_text(&format!("verify failed: {error:#}"));
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                status.set_text("verification stopped");
                button.set_sensitive(true);
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

fn fill_mcp(
    list: &gtk::ListBox,
    servers: &[Arc<McpServer>],
    failures: &[McpFailure],
    state: &Rc<RefCell<AppState>>,
) {
    while let Some(child) = list.first_child() { list.remove(&child); }
    for server in servers {
        let frame = gtk::Frame::new(None);
        frame.add_css_class("card");
        frame.set_margin_top(8); frame.set_margin_bottom(8); frame.set_margin_start(12); frame.set_margin_end(12);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.set_margin_top(12); content.set_margin_bottom(12); content.set_margin_start(14); content.set_margin_end(14);
        let title = gtk::Label::new(Some(&server.name)); title.set_xalign(0.0); title.add_css_class("title-3"); content.append(&title);
        let transport = gtk::Label::new(Some(&format!("{} · {}", server.transport_name(), server.state()))); transport.set_xalign(0.0); transport.add_css_class("dim-label"); content.append(&transport);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let verify = gtk::Button::with_label("Verify");
        let verify_status = gtk::Label::new(None);
        verify_status.set_xalign(0.0);
        verify_status.set_wrap(true);
        verify_status.add_css_class("dim-label");
        actions.append(&verify);
        actions.append(&verify_status);
        content.append(&actions);
        let verify_label = verify_status.clone();
        let verify_server = server.clone();
        let verify_state = state.clone();
        verify.connect_clicked(move |button| {
            verify_mcp_server(button, &verify_label, verify_server.clone(), &verify_state);
        });
        for tool in &server.tools {
            let line = gtk::Label::new(Some(&format!("{} — {}", tool.call_name, tool.description)));
            line.set_xalign(0.0); line.set_wrap(true); line.set_selectable(true); line.set_margin_top(4); content.append(&line);
        }
        frame.set_child(Some(&content));
        list.append(&frame);
    }
    if !failures.is_empty() {
        let heading = gtk::Label::new(Some("Failures")); heading.set_xalign(0.0); heading.add_css_class("title-3");
        heading.set_margin_top(16); heading.set_margin_bottom(4); heading.set_margin_start(14);
        list.append(&heading);
    }
    for failure in failures {
        let frame = gtk::Frame::new(None);
        frame.add_css_class("card");
        frame.set_margin_top(6); frame.set_margin_bottom(6); frame.set_margin_start(12); frame.set_margin_end(12);
        let error = gtk::Label::new(Some(&format!("{}: {}", failure.name, failure.error)));
        error.set_xalign(0.0); error.set_wrap(true); error.set_selectable(true); error.add_css_class("error");
        error.set_margin_top(10); error.set_margin_bottom(10); error.set_margin_start(14); error.set_margin_end(14);
        frame.set_child(Some(&error));
        list.append(&frame);
    }
}


fn refresh_file_rows(list: &gtk::ListBox, dir: &std::path::Path) {
    while let Some(child) = list.first_child() { list.remove(&child); }
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_key(|entry| (!entry.path().is_dir(), entry.file_name().to_string_lossy().to_lowercase()));
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let label_text = if path.is_dir() { format!("▸ {name}") } else { name.clone() };
        let label = gtk::Label::new(Some(&label_text));
        label.set_xalign(0.0);
        label.set_margin_top(5); label.set_margin_bottom(5); label.set_margin_start(10); label.set_margin_end(10);
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&path.to_string_lossy());
        row.set_child(Some(&label));
        list.append(&row);
    }
}

fn prompt_name<F: FnOnce(String) + 'static>(parent: &impl IsA<gtk::Window>, title: &str, initial: &str, callback: F) {
    let dialog = gtk::Window::builder().title(title).transient_for(parent).modal(true).default_width(380).build();
    let bar = gtk::HeaderBar::new();
    dialog.set_titlebar(Some(&bar));
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_margin_top(12); entry.set_margin_bottom(12); entry.set_margin_start(12); entry.set_margin_end(12);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12); content.set_margin_bottom(12); content.set_margin_start(12); content.set_margin_end(12);
    content.append(&entry);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    let apply = gtk::Button::with_label("OK");
    apply.add_css_class("suggested-action");
    let dialog_cancel = dialog.clone();
    cancel.connect_clicked(move |_| dialog_cancel.close());
    let apply_clone = apply.clone();
    let dialog_apply = dialog.clone();
    let entry_apply = entry.clone();
    let callback = Rc::new(RefCell::new(Some(callback)));
    apply.connect_clicked(move |_| {
        let name = entry_apply.text().to_string();
        if let Some(callback) = callback.borrow_mut().take() { callback(name); }
        dialog_apply.close();
    });
    entry.connect_activate(move |_| { apply_clone.emit_clicked(); });
    buttons.append(&cancel);
    buttons.append(&apply);
    content.append(&buttons);
    dialog.set_default_widget(Some(&apply));
    dialog.set_child(Some(&content));
    dialog.present();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffKind {
    Same,
    Add,
    Del,
}

#[derive(Clone)]
struct DiffLine {
    kind: DiffKind,
    text: String,
}

#[derive(Clone)]
struct Hunk {
    before: String,
    after: String,
    after_start: usize,
    after_line_count: usize,
}

fn line_diff(before: &str, after: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = before.split('\n').collect();
    let b: Vec<&str> = after.split('\n').collect();
    if a.len().saturating_mul(b.len()) > 400_000 {
        let mut out = Vec::with_capacity(a.len().max(b.len()));
        for index in 0..a.len().max(b.len()) {
            if a.get(index) == b.get(index) {
                out.push(DiffLine {
                    kind: DiffKind::Same,
                    text: a.get(index).copied().unwrap_or("").to_string(),
                });
            } else {
                if let Some(text) = a.get(index) {
                    out.push(DiffLine { kind: DiffKind::Del, text: (*text).to_string() });
                }
                if let Some(text) = b.get(index) {
                    out.push(DiffLine { kind: DiffKind::Add, text: (*text).to_string() });
                }
            }
        }
        return out;
    }
    let mut dp = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(DiffLine { kind: DiffKind::Same, text: a[i].to_string() });
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || dp[i + 1][j] >= dp[i][j + 1]) {
            out.push(DiffLine { kind: DiffKind::Del, text: a[i].to_string() });
            i += 1;
        } else {
            out.push(DiffLine { kind: DiffKind::Add, text: b[j].to_string() });
            j += 1;
        }
    }
    out
}

fn build_hunks(diff: &[DiffLine]) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut start: Option<usize> = None;
    let mut after_index = 0usize;
    for line in diff {
        if line.kind == DiffKind::Same {
            if !before.is_empty() || !after.is_empty() {
                hunks.push(Hunk {
                    before: before.join("\n"),
                    after: after.join("\n"),
                    after_start: start.unwrap_or(after_index),
                    after_line_count: after.len(),
                });
                before.clear();
                after.clear();
                start = None;
            }
            after_index += 1;
            continue;
        }
        if start.is_none() {
            start = Some(after_index);
        }
        if line.kind == DiffKind::Del {
            before.push(line.text.clone());
        } else {
            after.push(line.text.clone());
            after_index += 1;
        }
    }
    if !before.is_empty() || !after.is_empty() {
        hunks.push(Hunk {
            before: before.join("\n"),
            after: after.join("\n"),
            after_start: start.unwrap_or(after_index),
            after_line_count: after.len(),
        });
    }
    hunks
}

fn hunk_key(hunk: &Hunk) -> String {
    format!("{}\u{2192}{}", hunk.before, hunk.after)
}

fn hunk_preview(hunk: &Hunk) -> String {
    let mut preview = String::new();
    for line in hunk.before.lines() {
        preview.push_str(&format!("- {line}\n"));
    }
    for line in hunk.after.lines() {
        preview.push_str(&format!("+ {line}\n"));
    }
    if preview.is_empty() {
        preview.push_str("(no lines)\n");
    }
    if preview.chars().count() > 600 {
        preview = preview.chars().take(600).collect::<String>() + "…\n";
    }
    preview
}

fn reject_hunk_text(content: &str, hunk: &Hunk) -> String {
    let mut lines: Vec<&str> = content.split('\n').collect();
    let end = hunk.after_start.saturating_add(hunk.after_line_count);
    if hunk.after_start > lines.len() || end > lines.len() {
        return content.to_string();
    }
    let replacement: Vec<&str> = if hunk.before.is_empty() {
        Vec::new()
    } else {
        hunk.before.split('\n').collect()
    };
    lines.splice(hunk.after_start..end, replacement);
    lines.join("\n")
}

fn show_preview(parent: &impl IsA<gtk::Window>, path: std::path::PathBuf) {
    let title = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp"].contains(&ext.as_str()) {
        show_file_editor(parent, path);
        return;
    }
    let panel = adw::Window::builder().title(&title).transient_for(parent).default_width(800).default_height(600).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let picture = gtk::Picture::for_filename(&path);
    picture.set_can_shrink(true);
    toolbar.set_content(Some(&picture));
    panel.set_content(Some(&toolbar));
    panel.present();
}

fn make_diff_view() -> gtk::TextView {
    let view = gtk::TextView::new();
    view.set_monospace(true);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_wrap_mode(gtk::WrapMode::None);
    view.set_top_margin(8);
    view.set_left_margin(8);
    let buffer = view.buffer();
    for (name, color) in [("diff-add", "#237a3b"), ("diff-del", "#b3261e")] {
        let tag = gtk::TextTag::new(Some(name));
        tag.set_foreground(Some(color));
        buffer.tag_table().add(&tag);
    }
    view
}

fn set_diff_buffer(view: &gtk::TextView, lines: &[(DiffKind, String)]) {
    let buffer = view.buffer();
    buffer.set_text("");
    for (kind, text) in lines {
        let sign = match kind {
            DiffKind::Add => "+",
            DiffKind::Del => "-",
            DiffKind::Same => " ",
        };
        let line = format!("{sign} {text}\n");
        let mut iter = buffer.end_iter();
        match kind {
            DiffKind::Add => buffer.insert_with_tags_by_name(&mut iter, &line, &["diff-add"]),
            DiffKind::Del => buffer.insert_with_tags_by_name(&mut iter, &line, &["diff-del"]),
            DiffKind::Same => buffer.insert(&mut iter, &line),
        }
    }
}

struct FileEditorState {
    original: RefCell<String>,
    dismissed: RefCell<HashSet<String>>,
    editor: gtk::TextView,
    unified: gtk::TextView,
    split_left: gtk::TextView,
    split_right: gtk::TextView,
    hunk_box: gtk::Box,
    hunk_summary: gtk::Label,
}

impl FileEditorState {
    fn content(&self) -> String {
        let buffer = self.editor.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    fn set_content(&self, content: &str) {
        self.editor.buffer().set_text(content);
    }

    fn render_diff(&self) {
        let diff = line_diff(&self.original.borrow(), &self.content());
        let unified: Vec<(DiffKind, String)> = diff
            .iter()
            .map(|line| (line.kind, line.text.clone()))
            .collect();
        set_diff_buffer(&self.unified, &unified);
        let mut left = Vec::with_capacity(diff.len());
        let mut right = Vec::with_capacity(diff.len());
        for line in &diff {
            left.push(if line.kind == DiffKind::Add {
                (DiffKind::Same, String::new())
            } else {
                (line.kind, line.text.clone())
            });
            right.push(if line.kind == DiffKind::Del {
                (DiffKind::Same, String::new())
            } else {
                (line.kind, line.text.clone())
            });
        }
        set_diff_buffer(&self.split_left, &left);
        set_diff_buffer(&self.split_right, &right);
    }

    fn render_hunks(this: &Rc<Self>) {
        while let Some(child) = this.hunk_box.first_child() {
            this.hunk_box.remove(&child);
        }
        let diff = line_diff(&this.original.borrow(), &this.content());
        let hunks: Vec<Hunk> = build_hunks(&diff)
            .into_iter()
            .filter(|hunk| !this.dismissed.borrow().contains(&hunk_key(hunk)))
            .collect();
        this.hunk_summary.set_text(if hunks.is_empty() {
            "No pending hunks."
        } else {
            "Reject restores the original lines for that hunk."
        });
        for (index, hunk) in hunks.into_iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.set_margin_top(4);
            row.set_margin_bottom(4);
            row.set_margin_start(4);
            row.set_margin_end(4);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.set_hexpand(true);
            let heading = gtk::Label::new(Some(&format!("Hunk {}", index + 1)));
            heading.set_xalign(0.0);
            heading.add_css_class("heading");
            text.append(&heading);
            let preview = gtk::Label::new(Some(&hunk_preview(&hunk)));
            preview.set_xalign(0.0);
            preview.set_wrap(true);
            preview.set_selectable(true);
            preview.set_max_width_chars(100);
            preview.add_css_class("dim-label");
            text.append(&preview);
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            actions.set_valign(gtk::Align::Start);
            let reject = gtk::Button::with_label("Reject");
            let accept = gtk::Button::with_label("Accept");
            accept.add_css_class("suggested-action");
            actions.append(&reject);
            actions.append(&accept);
            row.append(&text);
            row.append(&actions);
            let state_reject = this.clone();
            let hunk_reject = hunk.clone();
            reject.connect_clicked(move |_| Self::reject_hunk(&state_reject, &hunk_reject));
            let state_accept = this.clone();
            let hunk_accept = hunk.clone();
            accept.connect_clicked(move |_| Self::accept_hunk(&state_accept, &hunk_accept));
            this.hunk_box.append(&row);
        }
    }

    fn refresh(this: &Rc<Self>) {
        this.render_diff();
        Self::render_hunks(this);
    }

    fn reject_hunk(this: &Rc<Self>, hunk: &Hunk) {
        let current = this.content();
        let updated = reject_hunk_text(&current, hunk);
        if updated != current {
            this.set_content(&updated);
        }
        this.dismissed.borrow_mut().insert(hunk_key(hunk));
        Self::refresh(this);
    }

    fn accept_hunk(this: &Rc<Self>, hunk: &Hunk) {
        this.dismissed.borrow_mut().insert(hunk_key(hunk));
        Self::render_hunks(this);
    }
}

fn show_file_editor(parent: &impl IsA<gtk::Window>, path: PathBuf) {
    let title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let contents = std::fs::read_to_string(&path).unwrap_or_default();
    let panel = adw::Window::builder()
        .title(&title)
        .transient_for(parent)
        .default_width(1000)
        .default_height(720)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    top.set_margin_top(8);
    top.set_margin_bottom(8);
    top.set_margin_start(12);
    top.set_margin_end(12);
    let path_label = gtk::Label::new(Some(&path.display().to_string()));
    path_label.set_xalign(0.0);
    path_label.set_hexpand(true);
    path_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    path_label.set_selectable(true);
    path_label.set_tooltip_text(Some(&path.to_string_lossy()));
    let view_button = gtk::Button::with_label("Diff");
    let split_button = gtk::Button::with_label("Split");
    split_button.set_visible(false);
    let close = gtk::Button::with_label("Close");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    save.set_sensitive(false);
    for button in [&view_button, &split_button, &close, &save] {
        button.set_valign(gtk::Align::Center);
    }
    top.append(&path_label);
    top.append(&view_button);
    top.append(&split_button);
    top.append(&close);
    top.append(&save);

    let editor = gtk::TextView::new();
    editor.set_monospace(true);
    editor.set_wrap_mode(gtk::WrapMode::None);
    editor.set_top_margin(8);
    editor.set_left_margin(8);
    editor.buffer().set_text(&contents);
    let editor_scroll = gtk::ScrolledWindow::builder()
        .child(&editor)
        .vexpand(true)
        .hexpand(true)
        .build();
    editor_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);

    let unified = make_diff_view();
    let unified_scroll = gtk::ScrolledWindow::builder()
        .child(&unified)
        .vexpand(true)
        .hexpand(true)
        .build();
    unified_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    let split_left = make_diff_view();
    let split_right = make_diff_view();
    let left_scroll = gtk::ScrolledWindow::builder()
        .child(&split_left)
        .vexpand(true)
        .hexpand(true)
        .build();
    let right_scroll = gtk::ScrolledWindow::builder()
        .child(&split_right)
        .vexpand(true)
        .hexpand(true)
        .build();
    left_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    right_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    let split_box = gtk::Paned::new(gtk::Orientation::Horizontal);
    split_box.set_start_child(Some(&left_scroll));
    split_box.set_end_child(Some(&right_scroll));
    split_box.set_position(480);
    split_box.set_wide_handle(true);
    let diff_stack = gtk::Stack::new();
    diff_stack.add_named(&unified_scroll, Some("unified"));
    diff_stack.add_named(&split_box, Some("split"));
    diff_stack.set_visible_child_name("unified");
    diff_stack.set_vexpand(true);
    diff_stack.set_hexpand(true);
    let hunk_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let hunk_summary = gtk::Label::new(Some("No pending hunks."));
    hunk_summary.set_xalign(0.0);
    hunk_summary.set_margin_start(4);
    hunk_summary.add_css_class("dim-label");
    let hunk_scroll = gtk::ScrolledWindow::builder()
        .child(&hunk_box)
        .min_content_height(80)
        .max_content_height(200)
        .propagate_natural_height(true)
        .build();
    hunk_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let diff_page = gtk::Box::new(gtk::Orientation::Vertical, 6);
    diff_page.set_margin_start(8);
    diff_page.set_margin_end(8);
    diff_page.set_margin_bottom(8);
    diff_page.append(&diff_stack);
    diff_page.append(&hunk_summary);
    diff_page.append(&hunk_scroll);
    let stack = gtk::Stack::new();
    stack.add_named(&editor_scroll, Some("edit"));
    stack.add_named(&diff_page, Some("diff"));
    stack.set_visible_child_name("edit");
    stack.set_vexpand(true);
    stack.set_hexpand(true);
    let status = gtk::Label::new(Some("Saved"));
    status.set_xalign(0.0);
    status.set_margin_top(6);
    status.set_margin_bottom(8);
    status.set_margin_start(12);
    status.add_css_class("dim-label");
    content.append(&top);
    content.append(&stack);
    content.append(&status);

    let state = Rc::new(FileEditorState {
        original: RefCell::new(contents),
        dismissed: RefCell::new(HashSet::new()),
        editor: editor.clone(),
        unified,
        split_left,
        split_right,
        hunk_box,
        hunk_summary,
    });

    let state_change = state.clone();
    let save_change = save.clone();
    let status_change = status.clone();
    editor.buffer().connect_changed(move |_| {
        let changed =
            FileEditorState::content(&state_change) != *state_change.original.borrow();
        save_change.set_sensitive(changed);
        status_change.set_text(if changed { "Unsaved changes" } else { "Saved" });
    });

    let state_view = state.clone();
    let stack_view = stack.clone();
    let split_visible = split_button.clone();
    let button_view = view_button.clone();
    view_button.connect_clicked(move |_| {
        let on_diff = stack_view
            .visible_child_name()
            .map(|name| name.as_str() == "diff")
            .unwrap_or(false);
        if on_diff {
            stack_view.set_visible_child_name("edit");
            button_view.set_label("Diff");
            split_visible.set_visible(false);
        } else {
            stack_view.set_visible_child_name("diff");
            button_view.set_label("Edit");
            split_visible.set_visible(true);
            FileEditorState::refresh(&state_view);
        }
    });

    let split_stack = diff_stack.clone();
    let split_label = split_button.clone();
    split_button.connect_clicked(move |_| {
        let on_split = split_stack
            .visible_child_name()
            .map(|name| name.as_str() == "split")
            .unwrap_or(false);
        if on_split {
            split_stack.set_visible_child_name("unified");
            split_label.set_label("Split");
        } else {
            split_stack.set_visible_child_name("split");
            split_label.set_label("Unified");
        }
    });

    let state_save = state.clone();
    let path_save = path.clone();
    let status_save = status.clone();
    let save_button = save.clone();
    save.connect_clicked(move |_| {
        let content = FileEditorState::content(&state_save);
        match std::fs::write(&path_save, content.as_bytes()) {
            Ok(()) => {
                *state_save.original.borrow_mut() = content;
                state_save.dismissed.borrow_mut().clear();
                save_button.set_sensitive(false);
                status_save.set_text("Saved");
                FileEditorState::refresh(&state_save);
            }
            Err(error) => status_save.set_text(&format!("Save failed: {error}")),
        }
    });
    let panel_close = panel.clone();
    close.connect_clicked(move |_| panel_close.close());

    FileEditorState::refresh(&state);
    toolbar.set_content(Some(&content));
    panel.set_content(Some(&toolbar));
    panel.present();
}

fn collect_image_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 3 || out.len() >= 300 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let hidden = path.file_name().map(|name| name.to_string_lossy().starts_with('.')).unwrap_or(false);
        if path.is_dir() {
            if !hidden {
                collect_image_files(&path, depth + 1, out);
            }
            continue;
        }
        let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
            out.push(path);
        }
    }
}

fn show_image_browser(parent: &impl IsA<gtk::Window>, root: &Path) {
    let panel = adw::Window::builder()
        .title("Images")
        .transient_for(parent)
        .default_width(900)
        .default_height(620)
        .build();
    let header = adw::HeaderBar::new();
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    let list_scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .min_content_width(250)
        .vexpand(true)
        .build();
    let caption = gtk::Label::new(Some("Select an image"));
    caption.set_xalign(0.0);
    caption.add_css_class("dim-label");
    caption.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    caption.set_margin_start(8);
    caption.set_margin_end(8);
    caption.set_margin_top(6);
    caption.set_margin_bottom(6);
    let picture = gtk::Picture::new();
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    let preview = gtk::Box::new(gtk::Orientation::Vertical, 0);
    preview.append(&caption);
    preview.append(&picture);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_start_child(Some(&list_scroll));
    paned.set_end_child(Some(&preview));
    paned.set_position(270);
    paned.set_resize_start_child(false);
    paned.set_wide_handle(true);

    let mut images = Vec::new();
    collect_image_files(root, 0, &mut images);
    images.sort();
    if images.is_empty() {
        let row = gtk::ListBoxRow::new();
        let label = gtk::Label::new(Some("No images in this workspace"));
        label.add_css_class("dim-label");
        label.set_margin_top(8);
        label.set_margin_bottom(8);
        label.set_margin_start(8);
        label.set_margin_end(8);
        row.set_child(Some(&label));
        list.append(&row);
    } else {
        for path in &images {
            let row = gtk::ListBoxRow::new();
            let label = gtk::Label::new(Some(
                &path.strip_prefix(root).unwrap_or(path).to_string_lossy(),
            ));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            label.set_tooltip_text(Some(&path.to_string_lossy()));
            label.set_margin_top(5);
            label.set_margin_bottom(5);
            label.set_margin_start(8);
            label.set_margin_end(8);
            row.set_child(Some(&label));
            row.set_widget_name(&path.to_string_lossy());
            list.append(&row);
        }
    }
    let picture_select = picture.clone();
    let caption_select = caption.clone();
    list.connect_row_selected(move |_, row| {
        let Some(row) = row else { return; };
        let path = PathBuf::from(row.widget_name().to_string());
        if path.as_os_str().is_empty() {
            return;
        }
        caption_select.set_text(&path.display().to_string());
        caption_select.set_tooltip_text(Some(&path.to_string_lossy()));
        picture_select.set_filename(Some(path));
    });
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
    }

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&paned));
    panel.set_content(Some(&toolbar));
    panel.present();
}

fn update_session_meta(state: &Rc<RefCell<AppState>>, id: &str, title: Option<String>, pinned: Option<bool>) {
    let (runtime, data) = { let st = state.borrow(); (st.runtime.clone(), st.data.clone()) };
    let _ = runtime.block_on(async {
        let mut index = session::SessionIndex::load(&data).await?;
        let mut meta = index.sessions.remove(id).unwrap_or_default();
        if let Some(title) = title {
            let title: String = title.trim().chars().take(120).collect();
            meta.title = if title.is_empty() { None } else { Some(title) };
        }
        if let Some(pinned) = pinned { meta.pinned = pinned; }
        index.sessions.insert(id.to_string(), meta);
        index.save(&data).await
    });
    if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
        state.borrow_mut().sessions = sessions;
    }
}

fn delete_session_file(state: &Rc<RefCell<AppState>>, id: &str) {
    let (runtime, data) = { let st = state.borrow(); (st.runtime.clone(), st.data.clone()) };
    let _ = runtime.block_on(async {
        if let Ok(session) = Session::open(&data, id).await { let _ = session.trash(&data).await; }
        if let Ok(mut index) = session::SessionIndex::load(&data).await { index.sessions.remove(id); let _ = index.save(&data).await; }
    });
    if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
        state.borrow_mut().sessions = sessions;
    }
}

fn urlencoding(value: &str) -> String {
    value.chars().map(|character| match character {
        'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => character.to_string(),
        ' ' => "+".to_string(),
        other => format!("%{:02X}", other as u32),
    }).collect()
}

fn copy_button(text: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name("edit-copy-symbolic");
    button.add_css_class("flat");
    button.set_tooltip_text(Some("Copy"));
    let value = text.to_string();
    button.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&value);
        }
    });
    button
}

fn add_message_actions(
    view: &ChatView,
    window: &impl IsA<gtk::Window>,
    session: &str,
    message_index: usize,
    content: &str,
    state: &Rc<RefCell<AppState>>,
    list: &gtk::ListBox,
    status: &gtk::Label,
) {
    if session.is_empty() || content.trim().is_empty() { return; }
    let message_id = format!("{session}:{message_index}");
    let text_copy = content.to_string();
    let copy = Rc::new(move || {
        if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&text_copy); }
    });
    let state_up = state.clone(); let status_up = status.clone(); let session_up = session.to_string(); let id_up = message_id.clone();
    let thumbs_up = Rc::new(move || {
        let data = state_up.borrow().data.clone();
        let _ = feedback::append(&data, &FeedbackEntry::new(session_up.clone(), id_up.clone(), 1, None));
        status_up.set_text("Feedback saved");
    });
    let state_down = state.clone(); let status_down = status.clone(); let session_down = session.to_string(); let id_down = message_id.clone(); let window_down = window.clone();
    let thumbs_down = Rc::new(move || {
        let data = state_down.borrow().data.clone();
        let session_reason = session_down.clone(); let id_reason = id_down.clone(); let status_reason = status_down.clone();
        prompt_name(&window_down, "What was wrong?", "", move |reason| {
            let reason = reason.trim().to_string();
            let _ = feedback::append(&data, &FeedbackEntry::new(session_reason.clone(), id_reason.clone(), -1, (!reason.is_empty()).then_some(reason)));
            status_reason.set_text("Feedback saved");
        });
    });
    let state_branch = state.clone(); let list_branch = list.clone(); let status_branch = status.clone(); let session_branch = session.to_string();
    let branch = Rc::new(move || {
        let (runtime, data) = { let st = state_branch.borrow(); (st.runtime.clone(), st.data.clone()) };
        let result = runtime.block_on(async {
            let source = Session::open(&data, &session_branch).await?;
            source.fork_at(&data, message_index.saturating_add(1), None).await
        });
        match result {
            Ok(fork) => {
                refresh_sessions(&state_branch, &list_branch);
                for index in 0.. {
                    let Some(row) = list_branch.row_at_index(index) else { break; };
                    if row.widget_name() == fork.id {
                        list_branch.emit_by_name::<()>("row-activated", &[&row]);
                        break;
                    }
                }
                status_branch.set_text("Branch created");
            }
            Err(error) => status_branch.set_text(&format!("Branch failed: {error}")),
        }
    });
    view.add_actions(&MessageActions {
        copy: Some(copy),
        thumbs_up: Some(thumbs_up),
        thumbs_down: Some(thumbs_down),
        branch: Some(branch),
    });
}

fn save_disabled_settings(state: &Rc<RefCell<AppState>>) {
    let (skills, plugins, path) = {
        let st = state.borrow();
        (st.disabled_skills.iter().cloned().collect::<Vec<_>>(), st.disabled_plugins.iter().cloned().collect::<Vec<_>>(), st.disabled_file.clone())
    };
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let _ = std::fs::write(path, serde_json::to_string_pretty(&serde_json::json!({"skills": skills, "plugins": plugins})).unwrap_or_default());
}

/// Persist the work-detail level and collapse behaviour, matching Altair.
fn save_work_settings(state: &Rc<RefCell<AppState>>) {
    let (detail, show_tool_calls, collapse, path, workspace, open_workspaces, composer_height) = {
        let st = state.borrow();
        let detail = match st.work_detail {
            WorkDetail::Compact => "compact", WorkDetail::Standard => "standard",
            WorkDetail::Detailed => "detailed", WorkDetail::Verbose => "verbose",
        };
        (detail.to_string(), st.show_tool_calls, st.collapse_work.clone(), st.work_file.clone(), st.workspace_id.clone(), st.open_workspaces.clone(), st.composer_height)
    };
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let _ = std::fs::write(path, serde_json::to_string_pretty(&serde_json::json!({
        "detail": detail,
        "show_tool_calls": show_tool_calls,
        "collapse": collapse,
        "workspace": workspace,
        "open_workspaces": open_workspaces,
        "composer_height": composer_height,
    })).unwrap_or_default());
}

/// Read the saved work settings, falling back to Altair's defaults.
fn load_work_settings(path: &std::path::Path) -> (WorkDetail, bool, String, Option<String>, i32, Vec<String>) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    let detail = value.get("detail").and_then(|v| v.as_str()).and_then(WorkDetail::parse).unwrap_or_default();
    let show_tool_calls = value.get("show_tool_calls").and_then(|v| v.as_bool()).unwrap_or(false);
    let collapse = value.get("collapse").and_then(|v| v.as_str()).unwrap_or("completion").to_string();
    let workspace = value.get("workspace").and_then(|v| v.as_str()).map(str::to_string);
    let open_workspaces = value.get("open_workspaces").and_then(|v| v.as_array())
        .map(|items| items.iter().filter_map(|value| value.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let composer = value.get("composer_height").and_then(|v| v.as_i64()).unwrap_or(160).clamp(96, 1200) as i32;
    (detail, show_tool_calls, collapse, workspace, composer, open_workspaces)
}

fn save_agent_settings(state: &Rc<RefCell<AppState>>) {
    let (effort, tool_profile, permission, teamwork, web_research, documents, path) = {
        let st = state.borrow();
        (
            st.reasoning_effort.clone(),
            st.tool_profile.clone(),
            st.permission_saved.clone(),
            st.teamwork,
            st.web_research,
            st.documents,
            st.agent_file.clone(),
        )
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        path,
        serde_json::to_string_pretty(&serde_json::json!({
            "effort": effort,
            "tool_profile": tool_profile,
            "permission": permission,
            "teamwork": teamwork,
            "web_research": web_research,
            "documents": documents,
        }))
        .unwrap_or_default(),
    );
}

fn load_agent_settings(path: &std::path::Path) -> (String, String, String, bool, bool, bool) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    let effort = match value.get("effort").and_then(|entry| entry.as_str()) {
        Some("low") => "low",
        Some("high") => "high",
        Some("max") => "max",
        _ => "off",
    };
    let tool_profile = match value.get("tool_profile").and_then(|entry| entry.as_str()) {
        Some("full") => "full",
        _ => "lean",
    };
    let permission = match value.get("permission").and_then(|entry| entry.as_str()) {
        Some("read-only") => "read-only",
        Some("accept-edits") => "accept-edits",
        Some("workspace-write") => "workspace-write",
        // Full Access is never persisted; it must be confirmed per session.
        _ => "workspace-write",
    };
    let teamwork = value
        .get("teamwork")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    let web_research = value
        .get("web_research")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    let documents = value
        .get("documents")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    (
        effort.to_string(),
        tool_profile.to_string(),
        permission.to_string(),
        teamwork,
        web_research,
        documents,
    )
}

fn refresh_subagent_panel(
    state: &Rc<RefCell<AppState>>,
    section: &gtk::Box,
    heading: &gtk::Label,
    list: &gtk::Box,
) {
    let subagents = state.borrow().subagents.clone();
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    if subagents.is_empty() {
        section.set_visible(false);
        return;
    }
    section.set_visible(true);
    heading.set_text(&format!("Subagents ({})", subagents.len()));
    for task in subagents {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        row.set_margin_start(8);
        row.set_margin_end(8);
        let name = gtk::Label::new(Some(&task.task_id));
        name.set_xalign(0.0);
        name.set_wrap(true);
        name.set_selectable(true);
        name.set_tooltip_text(Some(&task.task_id));
        let detail = gtk::Label::new(Some(&format!("{} · {}", task.state, task.detail)));
        detail.set_xalign(0.0);
        detail.set_wrap(true);
        detail.add_css_class("dim-label");
        row.append(&name);
        row.append(&detail);
        if matches!(task.state.as_str(), "queued" | "running") {
            let terminate = gtk::Button::with_label("Terminate");
            let state_click = state.clone();
            let section_click = section.clone();
            let heading_click = heading.clone();
            let list_click = list.clone();
            let task_id = task.task_id.clone();
            terminate.connect_clicked(move |_| {
                let terminated = harness_engine::orchestrator::AsyncRegistry::global()
                    .terminate(&task_id);
                if terminated {
                    let mut st = state_click.borrow_mut();
                    if let Some(entry) = st
                        .subagents
                        .iter_mut()
                        .find(|entry| entry.task_id == task_id)
                    {
                        entry.state = "terminated".to_string();
                        entry.detail = "terminated by user".to_string();
                    }
                }
                refresh_subagent_panel(
                    &state_click,
                    &section_click,
                    &heading_click,
                    &list_click,
                );
            });
            row.append(&terminate);
        }
        list.append(&row);
    }
}

fn permission_policy(mode: &str, plan_mode: bool, scopes: &mut ToolScopes) -> ToolPolicy {
    if plan_mode {
        return ToolPolicy::ReadOnly;
    }
    match mode {
        "read-only" => ToolPolicy::ReadOnly,
        "workspace-write" => {
            for pattern in ["host_bash", "mcp__*", "plugin__*"] {
                if !scopes.deny.iter().any(|item| item == pattern) {
                    scopes.deny.push(pattern.to_string());
                }
            }
            ToolPolicy::Full
        }
        "accept-edits" => {
            scopes.deny.retain(|item| item != "host_bash");
            scopes.rules.retain(|rule| rule.action != "shell");
            scopes
                .rules
                .push(PermissionRule::new("shell", "*", PermissionEffect::Ask));
            ToolPolicy::Full
        }
        "full-access" => {
            scopes.deny.retain(|item| item != "host_bash");
            ToolPolicy::Full
        }
        _ => ToolPolicy::ReadOnly,
    }
}

fn delegation_limits(
    orchestrator: bool,
    teamwork: bool,
    plan_mode: bool,
    tunables: &harness_engine::agent::SessionTunables,
) -> (usize, usize) {
    if plan_mode {
        return (0, 0);
    }
    if orchestrator || teamwork {
        (tunables.max_depth.max(2), tunables.max_children.max(4))
    } else {
        (0, 0)
    }
}

fn format_session(runtime: &Runtime, data: &Path, id: &str, format: &str) -> Option<(String, String)> {
    let session = runtime.block_on(Session::open(data, id)).ok()?;
    let messages = runtime.block_on(session.load_messages()).ok()?;
    let title = runtime.block_on(session::list_sessions(data)).ok()
        .and_then(|(items, _)| items.into_iter().find(|item| item.id == id).map(|item| item.title))
        .unwrap_or_else(|| "Vega chat".to_string());
    let mut text = String::new();
    if format == "md" { text.push_str(&format!("# {title}\n\n")); }
    else if format == "txt" { text.push_str(&format!("{title}\n\n")); }
    else if format == "html" { text.push_str(&format!("<h1>{}</h1>", html_escape(&title))); }
    for message in &messages {
        if message.role == "system" { continue; }
        let role = if message.role == "assistant" { "Agent" } else if message.role == "user" { "You" } else { "Tool" };
        let content = message.content.clone().unwrap_or_default();
        match format {
            "md" => text.push_str(&format!("## {role}\n\n{content}\n\n")),
            "html" => text.push_str(&format!("<h3>{role}</h3><pre>{}</pre>", html_escape(&content))),
            "json" => {}
            _ => text.push_str(&format!("{role}:\n{content}\n\n")),
        }
    }
    if format == "json" {
        text = serde_json::to_string_pretty(&serde_json::json!({"title": title, "session": id, "messages": messages})).unwrap_or_default();
    }
    if format == "html" {
        text = format!("<!doctype html><meta charset=\"utf-8\"><title>{}</title><body>{}</body>", html_escape(&title), text);
    }
    Some((title, text))
}

fn export_session(parent: &impl IsA<gtk::Window>, runtime: &Runtime, data: &Path, id: &str, format: &str) {
    let Some((title, content)) = format_session(runtime, data, id, format) else { return; };
    let (label, extension) = match format {
        "md" => ("Markdown", "md"),
        "json" => ("JSON", "json"),
        "html" => ("HTML", "html"),
        _ => ("text", "txt"),
    };
    let dialog_title = format!("Export chat as {label}");
    let chooser = gtk::FileChooserNative::builder()
        .title(&dialog_title)
        .transient_for(parent)
        .action(gtk::FileChooserAction::Save)
        .build();
    let suggested = format!("{}.{}", title.replace(['/', '\\'], "-"), extension);
    chooser.set_current_name(&suggested);
    chooser.connect_response(move |chooser, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(file) = chooser.file() {
                if let Some(path) = file.path() { let _ = std::fs::write(path, &content); }
            }
        }
        chooser.destroy();
    });
    chooser.show();
}


fn modelctl_json(args: &[&str]) -> Result<serde_json::Value, String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
    let modelctl = home.join(".local/bin/sirius-harness-modelctl");
    if !modelctl.is_file() {
        return Err("sirius-harness-modelctl is not installed".to_string());
    }
    let output = std::process::Command::new(modelctl).args(args).output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
}

const LONG_CONTEXT_TOKENS: usize = 49_152;

fn memory_profile_path() -> PathBuf {
    harness_engine::config_home().join("sirius-harness/session-profile.json")
}

fn write_memory_profile(session: &str, profile: MemoryProfile) -> Result<(), String> {
    let path = memory_profile_path();
    if profile == MemoryProfile::Default {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("removing {}: {error}", path.display())),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("creating {}: {error}", parent.display()))?;
    }
    let temp = path.with_extension("json.tmp");
    let body = serde_json::json!({
        "pid": std::process::id(),
        "session": session,
        "ctx_size": LONG_CONTEXT_TOKENS,
        "kv_offload": false,
        "mmproj_offload": false,
    });
    std::fs::write(&temp, serde_json::to_vec_pretty(&body).map_err(|error| error.to_string())?)
        .map_err(|error| format!("writing {}: {error}", temp.display()))?;
    std::fs::rename(&temp, &path).map_err(|error| format!("installing {}: {error}", path.display()))
}

fn begin_memory_profile_switch(
    state: Rc<RefCell<AppState>>,
    status: gtk::Label,
    target: MemoryProfile,
    session: Option<String>,
    responder: Option<std::sync::mpsc::SyncSender<Option<usize>>>,
) {
    status.set_text(match target {
        MemoryProfile::Long => "Switching this chat to the long-context profile…",
        MemoryProfile::Default => "Restoring the default memory profile…",
    });
    let modelctl = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/bin/sirius-harness-modelctl"))
        .unwrap_or_else(|| PathBuf::from("sirius-harness-modelctl"));
    let profile_session = session.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result: Result<Option<usize>, String> = (|| {
            if let Err(error) = write_memory_profile(profile_session.as_deref().unwrap_or(""), target) {
                return Err(error);
            }
            let restart = std::process::Command::new("systemctl")
                .args(["--user", "restart", "llama-server"])
                .output()
                .map_err(|error| error.to_string())?;
            if !restart.status.success() {
                let message = String::from_utf8_lossy(&restart.stderr).trim().to_string();
                let _ = write_memory_profile("", MemoryProfile::Default);
                let _ = std::process::Command::new("systemctl")
                    .args(["--user", "restart", "llama-server"])
                    .output();
                return Err(if message.is_empty() {
                    "llama-server did not restart".to_string()
                } else {
                    message
                });
            }
            let output = std::process::Command::new(&modelctl)
                .args(["start"])
                .output()
                .map_err(|error| error.to_string())?;
            if !output.status.success() {
                let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let _ = write_memory_profile("", MemoryProfile::Default);
                let _ = std::process::Command::new("systemctl")
                    .args(["--user", "restart", "llama-server"])
                    .output();
                return Err(if message.is_empty() {
                    "llama-server did not become healthy".to_string()
                } else {
                    message
                });
            }
            Ok(if target == MemoryProfile::Long {
                Some(LONG_CONTEXT_TOKENS)
            } else {
                None
            })
        })();
        let _ = sender.send(result);
    });
    let state_poll = state;
    let status_poll = status;
    let mut responder = responder;
    gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
        match receiver.try_recv() {
            Ok(Ok(window)) => {
                {
                    let mut st = state_poll.borrow_mut();
                    st.memory_profile_switching = false;
                    match target {
                        MemoryProfile::Long => {
                            st.memory_profile = MemoryProfile::Long;
                            st.memory_profile_session = session.clone();
                            status_poll.set_text("Long-context profile active: 49,152 tokens, KV on CPU (slower)");
                        }
                        MemoryProfile::Default => {
                            st.memory_profile = MemoryProfile::Default;
                            st.memory_profile_session = None;
                            status_poll.set_text("Default memory profile active");
                        }
                    }
                }
                if let Some(responder) = responder.take() {
                    let _ = responder.send(window);
                }
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                state_poll.borrow_mut().memory_profile_switching = false;
                status_poll.set_text(&format!("Memory profile switch failed: {error}"));
                if let Some(responder) = responder.take() {
                    let _ = responder.send(None);
                }
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state_poll.borrow_mut().memory_profile_switching = false;
                status_poll.set_text("Memory profile switch task stopped");
                if let Some(responder) = responder.take() {
                    let _ = responder.send(None);
                }
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

fn runtime_data_home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"))
}

fn last_json_line(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
}

fn runtime_tune_summary(tune: Option<&serde_json::Value>) -> String {
    let Some(tune) = tune else {
        return "No tune result yet.".to_string();
    };
    let settings = tune.get("best").or_else(|| tune.get("settings"));
    let mut summary = settings
        .and_then(serde_json::Value::as_object)
        .map(|settings| {
            settings
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{key}={}",
                        value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    if summary.is_empty() {
        summary = "No tune result yet.".to_string();
    }
    if let Some(at) = tune.get("at").and_then(serde_json::Value::as_str) {
        summary.push_str(&format!(" · {at}"));
    }
    summary
}

fn local_runtime_snapshot() -> Result<serde_json::Value, String> {
    let status = modelctl_json(&["status"])?;
    let selected = status
        .get("selected")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let active = status
        .get("active")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let healthy = status
        .get("healthy")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let selected_alias = selected
        .get("alias")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let data_home = runtime_data_home();
    let health = last_json_line(&data_home.join("sirius-harness/llama-health.jsonl"));
    let health = health.filter(|entry| {
        let model = entry.get("model").and_then(serde_json::Value::as_str).unwrap_or("");
        model == selected_alias || (!active.is_empty() && model == active)
    });
    let quant = health
        .as_ref()
        .and_then(|entry| entry.get("quant").and_then(serde_json::Value::as_str))
        .map(str::to_string);
    let n_ctx = health
        .as_ref()
        .and_then(|entry| entry.get("n_ctx").and_then(serde_json::Value::as_u64))
        .or_else(|| selected.get("ctx_size").and_then(serde_json::Value::as_u64));
    let slots = health
        .as_ref()
        .and_then(|entry| entry.get("slots").and_then(serde_json::Value::as_u64))
        .or_else(|| selected.get("parallel").and_then(serde_json::Value::as_u64));
    let projector = selected
        .get("mmproj")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty());
    let tune = last_json_line(&data_home.join("sirius-harness/llama-tune.jsonl"));
    Ok(serde_json::json!({
        "active": active,
        "healthy": healthy,
        "selected": selected,
        "quant": quant,
        "n_ctx": n_ctx,
        "slots": slots,
        "vision": projector.is_some(),
        "projector": projector,
        "tune": tune,
    }))
}

fn runtime_value_label() -> gtk::Label {
    let label = gtk::Label::new(None);
    label.add_css_class("dim-label");
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(56);
    label.set_tooltip_text(None);
    label
}

#[derive(Clone)]
struct RuntimeLabels {
    service: gtk::Label,
    active: gtk::Label,
    context: gtk::Label,
    quant: gtk::Label,
    slots: gtk::Label,
    vision: gtk::Label,
    tune: adw::ActionRow,
    status: gtk::Label,
}

fn apply_runtime_labels(labels: &RuntimeLabels, snapshot: Result<serde_json::Value, String>) {
    match snapshot {
        Ok(value) => {
            let healthy = value.get("healthy").and_then(serde_json::Value::as_bool).unwrap_or(false);
            labels.service.set_text(if healthy { "Healthy" } else { "Stopped" });
            let selected = value.get("selected").cloned().unwrap_or(serde_json::Value::Null);
            let active = value.get("active").and_then(serde_json::Value::as_str).unwrap_or("");
            let selected_name = selected
                .get("alias")
                .and_then(serde_json::Value::as_str)
                .or_else(|| selected.get("name").and_then(serde_json::Value::as_str))
                .unwrap_or("—");
            labels.active.set_text(if active.is_empty() { selected_name } else { active });
            let context = value
                .get("n_ctx")
                .and_then(serde_json::Value::as_u64)
                .or_else(|| selected.get("ctx_size").and_then(serde_json::Value::as_u64));
            labels.context.set_text(&context.map(|n| format!("{n} tokens")).unwrap_or_else(|| "—".to_string()));
            labels.quant.set_text(
                value
                    .get("quant")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("—"),
            );
            let slots = value
                .get("slots")
                .and_then(serde_json::Value::as_u64)
                .or_else(|| selected.get("parallel").and_then(serde_json::Value::as_u64));
            labels.slots.set_text(&slots.map(|n| n.to_string()).unwrap_or_else(|| "—".to_string()));
            let projector = value.get("projector").and_then(serde_json::Value::as_str);
            labels.vision.set_text(if projector.is_some() { "Ready" } else { "None" });
            labels.vision.set_tooltip_text(projector);
            labels.tune.set_subtitle(&runtime_tune_summary(value.get("tune")));
            labels.status.set_text("");
        }
        Err(error) => {
            labels.service.set_text("Unavailable");
            labels.active.set_text("—");
            labels.context.set_text("—");
            labels.quant.set_text("—");
            labels.slots.set_text("—");
            labels.vision.set_text("—");
            labels.vision.set_tooltip_text(None);
            labels.tune.set_subtitle("No tune result yet.");
            labels.status.set_text(&format!("Runtime status unavailable: {error}"));
        }
    }
}

fn refresh_runtime_labels(labels: &RuntimeLabels) {
    apply_runtime_labels(labels, local_runtime_snapshot());
}

fn run_runtime_action(
    action: &'static str,
    labels: &RuntimeLabels,
    state: &Rc<RefCell<AppState>>,
) {
    if state.borrow().busy {
        labels.status.set_text("Stop the running chat first.");
        return;
    }
    labels.status.set_text(match action {
        "start" => "Starting llama-server…",
        "stop" => "Stopping llama-server…",
        _ => "Restarting llama-server…",
    });
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(modelctl_json(&[action]));
    });
    let labels = labels.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
        match receiver.try_recv() {
            Ok(Ok(_)) => {
                refresh_runtime_labels(&labels);
                labels.status.set_text(match action {
                    "start" => "llama-server started.",
                    "stop" => "llama-server stopped.",
                    _ => "llama-server restarted.",
                });
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                labels.status.set_text(&format!("{action} failed: {error}"));
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk::glib::ControlFlow::Break,
        }
    });
}

fn attach_close_header(window: &adw::Window) {
    // AdwWindow forbids gtk_window_set_titlebar(); wrap the existing content
    // in an AdwToolbarView so the headerbar and its close button are supported.
    let content = window.content();
    window.set_content(None::<&gtk::Widget>);
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(true);
    header.set_show_end_title_buttons(true);
    header.set_decoration_layout(Some(":close"));
    let title = window.title().map(|value| value.to_string()).unwrap_or_default();
    let label = gtk::Label::new(Some(&title));
    label.add_css_class("title");
    header.set_title_widget(Some(&label));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    if let Some(content) = content {
        toolbar.set_content(Some(&content));
    }
    window.set_content(Some(&toolbar));
}

fn show_setup_check(parent: &impl IsA<gtk::Window>) {
    let dialog = adw::Window::builder()
        .title("Setup check")
        .transient_for(parent)
        .default_width(680)
        .default_height(560)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "Checks the model helper installation, systemd unit, model files, service state, and health endpoint.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    let status = gtk::Label::new(Some("Running setup checks…"));
    status.set_xalign(0.0);
    status.set_wrap(true);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    content.append(&intro);
    content.append(&status);
    content.append(&scroll);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);
    dialog.present();

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(modelctl_json(&["doctor"]));
    });
    gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
        match receiver.try_recv() {
            Ok(Ok(value)) => {
                while let Some(child) = list.first_child() {
                    list.remove(&child);
                }
                let ok = value.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false);
                status.set_text(if ok { "Setup looks ready." } else { "Setup needs attention." });
                for check in value
                    .get("checks")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let label = check.get("label").and_then(serde_json::Value::as_str).unwrap_or("Check");
                    let detail = check.get("detail").and_then(serde_json::Value::as_str).unwrap_or("");
                    let state = check.get("status").and_then(serde_json::Value::as_str).unwrap_or("warn");
                    let row = gtk::ListBoxRow::new();
                    let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
                    body.set_margin_top(5);
                    body.set_margin_bottom(5);
                    body.set_margin_start(8);
                    body.set_margin_end(8);
                    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let title = gtk::Label::new(Some(label));
                    title.set_xalign(0.0);
                    title.set_hexpand(true);
                    let state_label = gtk::Label::new(Some(match state {
                        "ok" => "OK",
                        "error" => "ERROR",
                        _ => "WARN",
                    }));
                    state_label.add_css_class("caption");
                    title_row.append(&title);
                    title_row.append(&state_label);
                    let detail_label = gtk::Label::new(Some(detail));
                    detail_label.set_xalign(0.0);
                    detail_label.set_wrap(true);
                    detail_label.set_selectable(true);
                    detail_label.add_css_class("dim-label");
                    body.append(&title_row);
                    body.append(&detail_label);
                    row.set_child(Some(&body));
                    list.append(&row);
                }
                gtk::glib::ControlFlow::Break
            }
            Ok(Err(error)) => {
                status.set_text(&format!("Setup check failed: {error}"));
                gtk::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk::glib::ControlFlow::Break,
        }
    });
}

fn composer_buffer_text(buffer: &sourceview5::Buffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

fn populate_prompt_templates_box(
    templates_box: &gtk::Box,
    buffer: &sourceview5::Buffer,
    popover: &gtk::Popover,
) {
    while let Some(child) = templates_box.first_child() {
        templates_box.remove(&child);
    }
    let heading = gtk::Label::new(Some("Prompt templates"));
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    heading.set_margin_start(6);
    heading.set_margin_end(6);
    heading.set_margin_top(4);
    templates_box.append(&heading);
    for template in harness_engine::presets::list_prompt_templates().unwrap_or_default() {
        let button = gtk::Button::with_label(&template.title);
        button.add_css_class("flat");
        button.set_tooltip_text(Some(&template.description));
        let insert_buffer = buffer.clone();
        let insert_popover = popover.clone();
        let content = template.content;
        button.connect_clicked(move |_| {
            let mut iter = insert_buffer.iter_at_mark(&insert_buffer.get_insert());
            insert_buffer.begin_user_action();
            insert_buffer.insert(&mut iter, &content);
            insert_buffer.place_cursor(&iter);
            insert_buffer.end_user_action();
            insert_popover.popdown();
        });
        templates_box.append(&button);
    }
    let note = gtk::Label::new(Some("Inserted at the cursor"));
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    note.set_margin_start(6);
    note.set_margin_end(6);
    note.set_margin_bottom(4);
    templates_box.append(&note);
}

fn workflow_settings_summary(settings: &harness_engine::presets::WorkflowSettings) -> String {
    let mut parts = vec![settings.effort.clone(), settings.permission.clone()];
    if settings.teamwork {
        parts.push("teamwork".into());
    }
    if settings.orchestrator {
        parts.push("orchestrator".into());
    }
    if settings.plan {
        parts.push("plan".into());
    }
    if settings.web {
        parts.push("web".into());
    }
    if settings.documents {
        parts.push("docs".into());
    }
    parts.join(" · ")
}

fn apply_library_preset(
    state: &Rc<RefCell<AppState>>,
    buffer: &sourceview5::Buffer,
    plan_toggle: &gtk::ToggleButton,
    preset: &harness_engine::presets::WorkflowPreset,
) {
    {
        let mut st = state.borrow_mut();
        st.reasoning_effort = preset.settings.effort.clone();
        st.teamwork = preset.settings.teamwork;
        st.orchestrator = preset.settings.orchestrator;
        st.plan_mode = preset.settings.plan;
        st.permission_mode = preset.settings.permission.clone();
        st.permission_saved = preset.settings.permission.clone();
        st.web_research = preset.settings.web;
        st.documents = preset.settings.documents;
    }
    let mode = if preset.settings.orchestrator {
        harness_engine::agent::AgentMode::Orchestrator
    } else {
        harness_engine::agent::AgentMode::Chat
    };
    let _ = mode.save();
    plan_toggle.set_active(preset.settings.plan);
    save_agent_settings(state);
    if !preset.prompt.is_empty() {
        buffer.set_text(&preset.prompt);
    }
}

fn refresh_library_prompt_list(
    buffer: &sourceview5::Buffer,
    list: &gtk::ListBox,
    status: &gtk::Label,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let templates = match harness_engine::presets::list_prompt_templates() {
        Ok(templates) => templates,
        Err(error) => {
            status.set_text(&format!("Prompt library unavailable: {error:#}"));
            return;
        }
    };
    for template in templates {
        let row = gtk::ListBoxRow::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let title = gtk::Label::new(Some(&format!(
            "{} ({})",
            template.title,
            if template.builtin { "built-in" } else { "custom" }
        )));
        title.set_xalign(0.0);
        title.add_css_class("heading");
        title.set_wrap(true);
        let description = gtk::Label::new(Some(&template.description));
        description.set_xalign(0.0);
        description.set_wrap(true);
        description.add_css_class("dim-label");
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let insert = gtk::Button::with_label("Insert");
        insert.add_css_class("flat");
        let insert_buffer = buffer.clone();
        let insert_status = status.clone();
        let insert_title = template.title.clone();
        let content = template.content.clone();
        insert.connect_clicked(move |_| {
            let mut iter = insert_buffer.iter_at_mark(&insert_buffer.get_insert());
            insert_buffer.begin_user_action();
            insert_buffer.insert(&mut iter, &content);
            insert_buffer.place_cursor(&iter);
            insert_buffer.end_user_action();
            insert_status.set_text(&format!("Inserted: {insert_title}"));
        });
        controls.append(&insert);
        if !template.builtin {
            let delete = gtk::Button::with_label("Delete");
            delete.add_css_class("flat");
            let delete_buffer = buffer.clone();
            let delete_list = list.clone();
            let delete_status = status.clone();
            let delete_id = template.id.clone();
            let delete_title = template.title.clone();
            delete.connect_clicked(move |_| {
                match harness_engine::presets::delete_prompt_template(&delete_id) {
                    Ok(true) => delete_status.set_text(&format!("Deleted: {delete_title}")),
                    Ok(false) => delete_status.set_text("Template was already removed"),
                    Err(error) => delete_status.set_text(&format!("Delete failed: {error:#}")),
                }
                refresh_library_prompt_list(&delete_buffer, &delete_list, &delete_status);
            });
            controls.append(&delete);
        }
        body.append(&title);
        body.append(&description);
        body.append(&controls);
        row.set_child(Some(&body));
        list.append(&row);
    }
}

fn refresh_library_preset_list(
    state: &Rc<RefCell<AppState>>,
    buffer: &sourceview5::Buffer,
    plan_toggle: &gtk::ToggleButton,
    list: &gtk::ListBox,
    status: &gtk::Label,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let presets = match harness_engine::presets::list_workflow_presets() {
        Ok(presets) => presets,
        Err(error) => {
            status.set_text(&format!("Workflow presets unavailable: {error:#}"));
            return;
        }
    };
    if presets.is_empty() {
        let empty = gtk::Label::new(Some("No workflow presets saved yet."));
        empty.set_xalign(0.0);
        empty.set_margin_top(8);
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for preset in presets {
        let row = gtk::ListBoxRow::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let title = gtk::Label::new(Some(&preset.name));
        title.set_xalign(0.0);
        title.add_css_class("heading");
        title.set_wrap(true);
        let settings = gtk::Label::new(Some(&workflow_settings_summary(&preset.settings)));
        settings.set_xalign(0.0);
        settings.set_wrap(true);
        settings.add_css_class("dim-label");
        let description = gtk::Label::new(Some(&preset.description));
        description.set_xalign(0.0);
        description.set_wrap(true);
        description.add_css_class("dim-label");
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let apply = gtk::Button::with_label("Apply");
        apply.add_css_class("suggested-action");
        let apply_state = state.clone();
        let apply_buffer = buffer.clone();
        let apply_plan = plan_toggle.clone();
        let apply_status = status.clone();
        let apply_preset = preset.clone();
        apply.connect_clicked(move |_| {
            apply_library_preset(&apply_state, &apply_buffer, &apply_plan, &apply_preset);
            apply_status.set_text(&format!("Applied preset: {}", apply_preset.name));
        });
        controls.append(&apply);
        let delete = gtk::Button::with_label("Delete");
        delete.add_css_class("flat");
        let delete_state = state.clone();
        let delete_buffer = buffer.clone();
        let delete_plan = plan_toggle.clone();
        let delete_list = list.clone();
        let delete_status = status.clone();
        let delete_id = preset.id.clone();
        let delete_name = preset.name.clone();
        delete.connect_clicked(move |_| {
            match harness_engine::presets::delete_workflow_preset(&delete_id) {
                Ok(true) => delete_status.set_text(&format!("Deleted preset: {delete_name}")),
                Ok(false) => delete_status.set_text("Preset was already removed"),
                Err(error) => delete_status.set_text(&format!("Delete failed: {error:#}")),
            }
            refresh_library_preset_list(
                &delete_state,
                &delete_buffer,
                &delete_plan,
                &delete_list,
                &delete_status,
            );
        });
        controls.append(&delete);
        body.append(&title);
        body.append(&settings);
        if !preset.description.is_empty() {
            body.append(&description);
        }
        body.append(&controls);
        row.set_child(Some(&body));
        list.append(&row);
    }
}

fn show_library(
    parent: &impl IsA<gtk::Window>,
    state: Rc<RefCell<AppState>>,
    buffer: sourceview5::Buffer,
    plan_toggle: gtk::ToggleButton,
) {
    let dialog = adw::Window::builder()
        .title("Prompt & workflow library")
        .transient_for(parent)
        .default_width(740)
        .default_height(650)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "Prompt templates can be inserted into the composer. Workflow presets save the prompt plus agent effort, permission, orchestration, and web/document settings. Full Access is never stored or granted by a preset.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);

    let prompt_controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let prompt_heading = gtk::Label::new(Some("Prompt templates"));
    prompt_heading.set_xalign(0.0);
    prompt_heading.set_hexpand(true);
    prompt_heading.add_css_class("heading");
    let save_prompt = gtk::Button::with_label("Save current prompt…");
    prompt_controls.append(&prompt_heading);
    prompt_controls.append(&save_prompt);
    content.append(&prompt_controls);
    let prompt_list = gtk::ListBox::new();
    prompt_list.set_selection_mode(gtk::SelectionMode::None);
    content.append(&prompt_list);

    let preset_controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let preset_heading = gtk::Label::new(Some("Workflow presets"));
    preset_heading.set_xalign(0.0);
    preset_heading.set_hexpand(true);
    preset_heading.add_css_class("heading");
    let save_workflow = gtk::Button::with_label("Save current workflow…");
    preset_controls.append(&preset_heading);
    preset_controls.append(&save_workflow);
    content.append(&preset_controls);
    let preset_list = gtk::ListBox::new();
    preset_list.set_selection_mode(gtk::SelectionMode::None);
    content.append(&preset_list);

    let status = gtk::Label::new(Some(""));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    content.append(&status);

    let scroll = gtk::ScrolledWindow::builder().child(&content).vexpand(true).build();
    dialog.set_content(Some(&scroll));
    attach_close_header(&dialog);

    refresh_library_prompt_list(&buffer, &prompt_list, &status);
    refresh_library_preset_list(&state, &buffer, &plan_toggle, &preset_list, &status);

    let save_prompt_dialog = dialog.clone();
    let save_prompt_buffer = buffer.clone();
    let save_prompt_list = prompt_list.clone();
    let save_prompt_status = status.clone();
    save_prompt.connect_clicked(move |_| {
        let prompt = composer_buffer_text(&save_prompt_buffer);
        if prompt.trim().is_empty() {
            save_prompt_status.set_text("Write a prompt before saving a template.");
            return;
        }
        let parent_dialog = save_prompt_dialog.clone();
        let buffer = save_prompt_buffer.clone();
        let list = save_prompt_list.clone();
        let status = save_prompt_status.clone();
        prompt_name(&parent_dialog, "Save prompt template", "", move |name| {
            if name.trim().is_empty() {
                status.set_text("Template name is empty.");
                return;
            }
            match harness_engine::presets::save_prompt_template(
                None,
                name.trim(),
                "Saved from the composer.",
                &prompt,
            ) {
                Ok(template) => {
                    status.set_text(&format!("Saved template: {}", template.title));
                    refresh_library_prompt_list(&buffer, &list, &status);
                }
                Err(error) => status.set_text(&format!("Save failed: {error:#}")),
            }
        });
    });

    let save_workflow_dialog = dialog.clone();
    let save_workflow_state = state.clone();
    let save_workflow_buffer = buffer.clone();
    let save_workflow_list = preset_list.clone();
    let save_workflow_status = status.clone();
    let save_workflow_plan = plan_toggle.clone();
    save_workflow.connect_clicked(move |_| {
        let prompt = composer_buffer_text(&save_workflow_buffer);
        let settings = {
            let st = save_workflow_state.borrow();
            harness_engine::presets::WorkflowSettings {
                effort: st.reasoning_effort.clone(),
                teamwork: st.teamwork,
                orchestrator: st.orchestrator,
                plan: st.plan_mode,
                permission: st.permission_saved.clone(),
                web: st.web_research,
                documents: st.documents,
            }
        };
        let parent_dialog = save_workflow_dialog.clone();
        let state = save_workflow_state.clone();
        let buffer = save_workflow_buffer.clone();
        let list = save_workflow_list.clone();
        let status = save_workflow_status.clone();
        let plan = save_workflow_plan.clone();
        prompt_name(&parent_dialog, "Save workflow preset", "", move |name| {
            if name.trim().is_empty() {
                status.set_text("Preset name is empty.");
                return;
            }
            match harness_engine::presets::save_workflow_preset(
                None,
                name.trim(),
                "Saved from the current chat.",
                &prompt,
                settings,
            ) {
                Ok(preset) => {
                    status.set_text(&format!("Saved preset: {}", preset.name));
                    refresh_library_preset_list(&state, &buffer, &plan, &list, &status);
                }
                Err(error) => status.set_text(&format!("Save failed: {error:#}")),
            }
        });
    });

    dialog.present();
}

fn load_comparison_session(
    state: &Rc<RefCell<AppState>>,
    id: &str,
) -> (String, String, Vec<harness_engine::llm::Message>, Option<String>) {
    let (runtime, data, summary) = {
        let st = state.borrow();
        let summary = st.sessions.iter().find(|session| session.id == id).cloned();
        (st.runtime.clone(), st.data.clone(), summary)
    };
    let title = summary
        .as_ref()
        .map(|session| session.title.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| id.to_string());
    let meta = summary
        .as_ref()
        .map(|session| {
            format!(
                "{} · {} · {} message(s)",
                session.model,
                if session.workspace_name.is_empty() { &session.workspace } else { &session.workspace_name },
                session.message_count
            )
        })
        .unwrap_or_else(|| id.to_string());
    let result = runtime.block_on(async {
        let session = harness_engine::session::Session::open(&data, id).await?;
        session.load_messages().await
    });
    match result {
        Ok(messages) => (title, meta, messages, None),
        Err(error) => (title, meta, Vec::new(), Some(format!("{error:#}"))),
    }
}

fn comparison_column(
    title: String,
    meta: String,
    messages: Vec<harness_engine::llm::Message>,
    error: Option<String>,
) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 4);
    body.set_margin_top(8);
    body.set_margin_bottom(8);
    body.set_margin_start(10);
    body.set_margin_end(10);
    let title_label = gtk::Label::new(Some(&title));
    title_label.set_xalign(0.0);
    title_label.set_wrap(true);
    title_label.add_css_class("heading");
    let meta_label = gtk::Label::new(Some(&meta));
    meta_label.set_xalign(0.0);
    meta_label.set_wrap(true);
    meta_label.add_css_class("dim-label");
    body.append(&title_label);
    body.append(&meta_label);
    if let Some(error) = error {
        let label = gtk::Label::new(Some(&format!("Could not load this chat: {error}")));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.add_css_class("dim-label");
        body.append(&label);
    } else {
        let mut shown = 0usize;
        for message in messages.iter().filter(|message| message.role != "system") {
            if shown > 0 {
                body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let role = match message.role.as_str() {
                "user" => "User",
                "assistant" => "Assistant",
                "tool" => "Tool",
                other => other,
            };
            let content = message.content.clone().unwrap_or_default();
            let content = if content.trim().is_empty() {
                if message.tool_calls.is_some() { "(tool call)" } else { "(empty)" }
            } else {
                content.as_str()
            };
            let role_label = gtk::Label::new(Some(role));
            role_label.set_xalign(0.0);
            role_label.add_css_class("caption");
            role_label.add_css_class("dim-label");
            let text = gtk::Label::new(Some(content));
            text.set_xalign(0.0);
            text.set_wrap(true);
            text.set_selectable(true);
            body.append(&role_label);
            body.append(&text);
            shown += 1;
        }
        if shown == 0 {
            let empty = gtk::Label::new(Some("No messages in this chat."));
            empty.set_xalign(0.0);
            empty.add_css_class("dim-label");
            body.append(&empty);
        }
    }
    scroll.set_child(Some(&body));
    scroll
}

fn show_session_compare(
    parent: &impl IsA<gtk::Window>,
    state: Rc<RefCell<AppState>>,
    left_id: String,
    right_id: String,
) {
    let (left_title, left_meta, left_messages, left_error) =
        load_comparison_session(&state, &left_id);
    let (right_title, right_meta, right_messages, right_error) =
        load_comparison_session(&state, &right_id);
    let left = comparison_column(left_title, left_meta, left_messages, left_error);
    let right = comparison_column(right_title, right_meta, right_messages, right_error);
    let dialog = adw::Window::builder()
        .title("Compare chats")
        .transient_for(parent)
        .default_width(1240)
        .default_height(780)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "Messages are shown in order; the two columns scroll independently. System prompts are omitted.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_vexpand(true);
    paned.set_position(600);
    paned.set_start_child(Some(&left));
    paned.set_end_child(Some(&right));
    content.append(&paned);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);
    dialog.present();
}

fn reload_vega_sessions(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    let (runtime, data) = {
        let st = state.borrow();
        (st.runtime.clone(), st.data.clone())
    };
    if let Ok((sessions, _)) = runtime.block_on(harness_engine::session::list_sessions(&data)) {
        state.borrow_mut().sessions = sessions;
        refresh_sessions(state, list);
    }
}

fn sync_report_summary(report: &harness_engine::sync::SyncReport) -> String {
    format!(
        "Synced as {} · pushed {} · pulled {} · unchanged {} · {} shared",
        report.owner,
        report.pushed,
        report.pulled,
        report.unchanged,
        report.shared.len()
    )
}

fn refresh_sync_shared_list(
    list: &gtk::ListBox,
    status: &gtk::Label,
    state: &Rc<RefCell<AppState>>,
    session_list: &gtk::ListBox,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let runtime = {
        let st = state.borrow();
        st.runtime.clone()
    };
    let shared = match runtime.block_on(harness_engine::sync::list_shared_sessions()) {
        Ok(shared) => shared,
        Err(error) => {
            status.set_text(&format!("Could not read shared sessions: {error:#}"));
            return;
        }
    };
    if shared.is_empty() {
        let empty = gtk::Label::new(Some("No shared sessions from other owners yet."));
        empty.set_xalign(0.0);
        empty.set_margin_top(8);
        empty.add_css_class("dim-label");
        list.append(&empty);
        return;
    }
    for session in shared {
        let row = gtk::ListBoxRow::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let title = gtk::Label::new(Some(&format!("{} · {}", session.owner, session.title)));
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.add_css_class("heading");
        let meta = gtk::Label::new(Some(&format!(
            "{} · {} · {} message(s)",
            session.model, session.workspace_name, session.message_count
        )));
        meta.set_xalign(0.0);
        meta.set_wrap(true);
        meta.add_css_class("dim-label");
        let import = gtk::Button::with_label("Import copy");
        import.add_css_class("flat");
        let import_state = state.clone();
        let import_session_list = session_list.clone();
        let import_status = status.clone();
        let import_owner = session.owner_id.clone();
        let import_id = session.id.clone();
        import.connect_clicked(move |_| {
            let (runtime, data) = {
                let st = import_state.borrow();
                (st.runtime.clone(), st.data.clone())
            };
            match runtime.block_on(harness_engine::sync::import_shared_session(
                &data,
                &import_owner,
                &import_id,
            )) {
                Ok(summary) => {
                    import_status.set_text(&format!("Imported: {}", summary.title));
                    reload_vega_sessions(&import_state, &import_session_list);
                }
                Err(error) => import_status.set_text(&format!("Import failed: {error:#}")),
            }
        });
        body.append(&title);
        body.append(&meta);
        body.append(&import);
        row.set_child(Some(&body));
        list.append(&row);
    }
}

fn show_sync(
    parent: &impl IsA<gtk::Window>,
    state: Rc<RefCell<AppState>>,
    session_list: gtk::ListBox,
) {
    let config = harness_engine::sync::load_sync_config().unwrap_or_default();
    let dialog = adw::Window::builder()
        .title("Sync & sharing")
        .transient_for(parent)
        .default_width(760)
        .default_height(650)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "Sync through a shared folder or an authenticated hosted sync server. Sessions are copied into the selected namespace; other owners' chats appear below as shared sessions.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);

    let initial_mode = if config.mode == "hosted" { "hosted" } else { "folder" };
    let mode_label = gtk::Label::new(Some("Sync mode"));
    mode_label.set_xalign(0.0);
    content.append(&mode_label);
    let mode_combo = gtk::ComboBoxText::new();
    mode_combo.append(Some("folder"), "Shared folder");
    mode_combo.append(Some("hosted"), "Hosted server");
    mode_combo.set_active_id(Some(initial_mode));
    content.append(&mode_combo);

    let folder_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let owner_label = gtk::Label::new(Some("Your name"));
    owner_label.set_xalign(0.0);
    folder_section.append(&owner_label);
    let owner_entry = gtk::Entry::new();
    owner_entry.set_placeholder_text(Some("Owner name shown to other people"));
    owner_entry.set_text(&config.owner);
    folder_section.append(&owner_entry);
    let folder_label = gtk::Label::new(Some("Sync folder"));
    folder_label.set_xalign(0.0);
    folder_section.append(&folder_label);
    let folder_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let folder_entry = gtk::Entry::new();
    folder_entry.set_hexpand(true);
    folder_entry.set_placeholder_text(Some("/path/to/a/cloud-synced/folder"));
    folder_entry.set_text(&config.folder);
    let browse = gtk::Button::with_label("Browse…");
    let browse_window = dialog.clone();
    let browse_entry = folder_entry.clone();
    browse.connect_clicked(move |_| {
        let chooser = gtk::FileChooserNative::builder()
            .title("Choose sync folder")
            .transient_for(&browse_window)
            .action(gtk::FileChooserAction::SelectFolder)
            .build();
        let entry = browse_entry.clone();
        chooser.connect_response(move |chooser, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    entry.set_text(&path.display().to_string());
                }
            }
            chooser.destroy();
        });
        chooser.show();
    });
    folder_row.append(&folder_entry);
    folder_row.append(&browse);
    folder_section.append(&folder_row);
    content.append(&folder_section);

    let hosted_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let server_label = gtk::Label::new(Some("Sync server URL"));
    server_label.set_xalign(0.0);
    hosted_section.append(&server_label);
    let server_entry = gtk::Entry::new();
    server_entry.set_placeholder_text(Some("https://harness.example.com:8798"));
    server_entry.set_text(&config.server_url);
    hosted_section.append(&server_entry);
    let token_label = gtk::Label::new(Some("Account token"));
    token_label.set_xalign(0.0);
    hosted_section.append(&token_label);
    let token_entry = gtk::Entry::new();
    token_entry.set_visibility(false);
    token_entry.set_placeholder_text(Some("Token issued by the sync server administrator"));
    token_entry.set_text(&config.token);
    hosted_section.append(&token_entry);
    let hosted_note = gtk::Label::new(Some(
        "Hosted sync uses per-account bearer tokens and a server-side account namespace. Ask the server administrator for an account token.",
    ));
    hosted_note.set_xalign(0.0);
    hosted_note.set_wrap(true);
    hosted_note.add_css_class("dim-label");
    hosted_section.append(&hosted_note);
    content.append(&hosted_section);
    folder_section.set_visible(initial_mode == "folder");
    hosted_section.set_visible(initial_mode == "hosted");
    let mode_folder = folder_section.clone();
    let mode_hosted = hosted_section.clone();
    mode_combo.connect_changed(move |combo| {
        let hosted = combo.active_id().as_deref() == Some("hosted");
        mode_folder.set_visible(!hosted);
        mode_hosted.set_visible(hosted);
    });

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let save = gtk::Button::with_label("Save");
    let run = gtk::Button::with_label("Sync now");
    run.add_css_class("suggested-action");
    buttons.append(&save);
    buttons.append(&run);
    content.append(&buttons);
    let status = gtk::Label::new(Some(if config.last_sync_at > 0 {
        "Sync has run before."
    } else {
        "Not synced yet."
    }));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    content.append(&status);

    let shared_heading = gtk::Label::new(Some("Shared sessions"));
    shared_heading.set_xalign(0.0);
    shared_heading.add_css_class("heading");
    content.append(&shared_heading);
    let shared_list = gtk::ListBox::new();
    shared_list.set_selection_mode(gtk::SelectionMode::None);
    let shared_scroll = gtk::ScrolledWindow::builder().child(&shared_list).vexpand(true).build();
    content.append(&shared_scroll);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);
    refresh_sync_shared_list(&shared_list, &status, &state, &session_list);

    let save_owner = owner_entry.clone();
    let save_folder = folder_entry.clone();
    let save_mode = mode_combo.clone();
    let save_server = server_entry.clone();
    let save_token = token_entry.clone();
    let save_status = status.clone();
    let save_shared = shared_list.clone();
    let save_state = state.clone();
    let save_sessions = session_list.clone();
    save.connect_clicked(move |_| {
        let mode = save_mode.active_id().unwrap_or_else(|| "folder".into()).to_string();
        let result = if mode == "hosted" {
            harness_engine::sync::save_hosted_sync_config(&save_server.text(), &save_token.text())
        } else {
            harness_engine::sync::save_sync_config(&save_folder.text(), &save_owner.text())
        };
        match result {
            Ok(_) => {
                save_status.set_text("Sync settings saved.");
                refresh_sync_shared_list(&save_shared, &save_status, &save_state, &save_sessions);
            }
            Err(error) => save_status.set_text(&format!("Save failed: {error:#}")),
        }
    });

    let run_owner = owner_entry.clone();
    let run_folder = folder_entry.clone();
    let run_mode = mode_combo.clone();
    let run_server = server_entry.clone();
    let run_token = token_entry.clone();
    let run_status = status.clone();
    let run_shared = shared_list.clone();
    let run_state = state.clone();
    let run_sessions = session_list.clone();
    run.connect_clicked(move |_| {
        let mode = run_mode.active_id().unwrap_or_else(|| "folder".into()).to_string();
        let save_result = if mode == "hosted" {
            harness_engine::sync::save_hosted_sync_config(&run_server.text(), &run_token.text())
        } else {
            harness_engine::sync::save_sync_config(&run_folder.text(), &run_owner.text())
        };
        if let Err(error) = save_result {
            run_status.set_text(&format!("Save failed: {error:#}"));
            return;
        }
        let (runtime, data) = {
            let st = run_state.borrow();
            (st.runtime.clone(), st.data.clone())
        };
        run_status.set_text("Syncing…");
        let (sender, receiver) = std::sync::mpsc::channel();
        runtime.spawn(async move {
            let _ = sender.send(harness_engine::sync::sync_now(&data).await);
        });
        let poll_state = run_state.clone();
        let poll_sessions = run_sessions.clone();
        let poll_status = run_status.clone();
        let poll_shared = run_shared.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
            match receiver.try_recv() {
                Ok(Ok(report)) => {
                    poll_status.set_text(&sync_report_summary(&report));
                    reload_vega_sessions(&poll_state, &poll_sessions);
                    refresh_sync_shared_list(&poll_shared, &poll_status, &poll_state, &poll_sessions);
                    gtk::glib::ControlFlow::Break
                }
                Ok(Err(error)) => {
                    poll_status.set_text(&format!("Sync failed: {error:#}"));
                    gtk::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    poll_status.set_text("Sync task stopped.");
                    gtk::glib::ControlFlow::Break
                }
            }
        });
    });
    dialog.present();
}

fn human_bytes(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    } else if bytes > 0 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        "missing or unknown size".to_string()
    }
}

fn detail_row(content: &gtk::Box, label: &str, value: &str) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let key = gtk::Label::new(Some(label));
    key.set_xalign(0.0);
    key.add_css_class("dim-label");
    let value = gtk::Label::new(Some(value));
    value.set_xalign(0.0);
    value.set_hexpand(true);
    value.set_wrap(true);
    value.set_selectable(true);
    row.append(&key);
    row.append(&value);
    content.append(&row);
}

fn detail_heading(content: &gtk::Box, text: &str) {
    let heading = gtk::Label::new(Some(text));
    heading.set_xalign(0.0);
    heading.set_margin_top(8);
    heading.add_css_class("heading");
    content.append(&heading);
}

fn detail_companion(
    content: &gtk::Box,
    heading: &str,
    value: Option<&serde_json::Value>,
) {
    detail_heading(content, heading);
    let Some(companion) = value.filter(|value| value.is_object()) else {
        let none = gtk::Label::new(Some("Not configured or found."));
        none.set_xalign(0.0);
        none.add_css_class("dim-label");
        content.append(&none);
        return;
    };
    let present = companion.get("present").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let name = companion.get("name").and_then(serde_json::Value::as_str).unwrap_or("unknown");
    let source = companion.get("source").and_then(serde_json::Value::as_str).unwrap_or("unknown");
    let size = companion.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let path = companion.get("path").and_then(serde_json::Value::as_str).unwrap_or("");
    detail_row(
        content,
        "Status",
        if present { "present" } else { "missing" },
    );
    detail_row(content, "File", &format!("{name} · {} · source: {source}", human_bytes(size)));
    if !path.is_empty() {
        detail_row(content, "Path", path);
    }
}

fn show_model_details(parent: &impl IsA<gtk::Window>, path: &Path) {
    let path_string = path.to_string_lossy().to_string();
    let value = modelctl_json(&["details", &path_string]);
    let dialog = adw::Window::builder()
        .title("Model details")
        .transient_for(parent)
        .default_width(800)
        .default_height(720)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    match value {
        Err(error) => {
            let label = gtk::Label::new(Some(&format!("Could not load model details: {error}")));
            label.set_xalign(0.0);
            label.set_wrap(true);
            content.append(&label);
        }
        Ok(value) => {
            let alias = value.get("alias").and_then(serde_json::Value::as_str).unwrap_or("Model");
            let title = gtk::Label::new(Some(alias));
            title.set_xalign(0.0);
            title.add_css_class("title-3");
            content.append(&title);
            let path_label = gtk::Label::new(Some(&path_string));
            path_label.set_xalign(0.0);
            path_label.set_wrap(true);
            path_label.set_selectable(true);
            path_label.add_css_class("dim-label");
            content.append(&path_label);

            let missing = value
                .get("missing_shards")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if !missing.is_empty() {
                let warning = gtk::Label::new(Some(&format!(
                    "Incomplete split model; missing: {missing}"
                )));
                warning.set_xalign(0.0);
                warning.set_wrap(true);
                warning.set_selectable(true);
                warning.add_css_class("heading");
                content.append(&warning);
            }

            detail_heading(&content, "Model");
            let size = value.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0);
            let quant = value.get("quant").and_then(serde_json::Value::as_str).unwrap_or("unknown quant");
            let architecture = value
                .get("architecture")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown architecture");
            let split_count = value.get("split_count").and_then(serde_json::Value::as_u64).unwrap_or(1);
            detail_row(
                &content,
                "Files",
                &format!("{} · {quant} · {architecture} · {split_count} shard(s)", human_bytes(size)),
            );
            let selected = value.get("selected").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let active = value.get("active").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let healthy = value.get("healthy").and_then(serde_json::Value::as_bool).unwrap_or(false);
            detail_row(&content, "Selected", if selected { "yes" } else { "no" });
            detail_row(
                &content,
                "Runtime",
                if active {
                    "active and healthy"
                } else if healthy {
                    "healthy, not active"
                } else {
                    "not healthy"
                },
            );

            detail_heading(&content, "Shards");
            if let Some(shards) = value.get("shards").and_then(serde_json::Value::as_array) {
                if shards.is_empty() {
                    let none = gtk::Label::new(Some("No shard information."));
                    none.set_xalign(0.0);
                    none.add_css_class("dim-label");
                    content.append(&none);
                }
                for shard in shards {
                    let index = shard.get("index").and_then(serde_json::Value::as_u64).unwrap_or(1);
                    let count = shard.get("count").and_then(serde_json::Value::as_u64).unwrap_or(1);
                    let name = shard.get("name").and_then(serde_json::Value::as_str).unwrap_or("unknown");
                    let present = shard.get("present").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    let shard_size = shard.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0);
                    let shard_path = shard.get("path").and_then(serde_json::Value::as_str).unwrap_or("");
                    detail_row(
                        &content,
                        &format!("Shard {index} of {count}"),
                        &format!(
                            "{name} · {} · {}",
                            human_bytes(shard_size),
                            if present { "present" } else { "MISSING" }
                        ),
                    );
                    if !shard_path.is_empty() {
                        detail_row(&content, "Path", shard_path);
                    }
                }
            }

            detail_companion(
                &content,
                "Vision projector",
                value.get("mmproj"),
            );
            detail_companion(
                &content,
                "Extra shard (PLE)",
                value.get("ple"),
            );

            if let Some(tuning) = value.get("tuning").and_then(serde_json::Value::as_object) {
                if !tuning.is_empty() {
                    detail_heading(&content, "Selected tuning");
                    let mut entries = tuning.iter().collect::<Vec<_>>();
                    entries.sort_by_key(|(key, _)| key.as_str());
                    for (key, value) in entries {
                        let text = value
                            .as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| value.to_string());
                        detail_row(&content, key, &text);
                    }
                }
            }
        }
    }
    let scroll = gtk::ScrolledWindow::builder().child(&content).vexpand(true).build();
    dialog.set_content(Some(&scroll));
    attach_close_header(&dialog);
    dialog.present();
}

fn performance_tps(value: Option<f64>) -> String {
    value.map(|value| format!("{value:.1} tok/s")).unwrap_or_else(|| "—".to_string())
}

fn performance_settings(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(serde_json::Value::as_object)
        .map(|settings| {
            settings
                .iter()
                .map(|(key, value)| {
                    let text = value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string());
                    format!("{key}={text}")
                })
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default()
}

fn refresh_performance_view(
    list: &gtk::ListBox,
    summary: &gtk::Label,
    status: &gtk::Label,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let value = match modelctl_json(&["history"]) {
        Ok(value) => value,
        Err(error) => {
            summary.set_text("");
            status.set_text(&format!("Could not load performance history: {error}"));
            return;
        }
    };
    let active = value.get("active").and_then(serde_json::Value::as_str).unwrap_or("—");
    let healthy = value.get("healthy").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let benchmarks = value
        .get("benchmarks")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tune = value
        .get("tune")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let latest = benchmarks.first();
    let latest_line = latest
        .map(|entry| {
            let cold = entry.get("cold");
            let warm = entry.get("warm");
            format!(
                "Latest benchmark: cold {} prefill / {} decode · warm {} prefill / {} decode",
                performance_tps(cold.and_then(|run| run.get("prefill_tps")).and_then(serde_json::Value::as_f64)),
                performance_tps(cold.and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64)),
                performance_tps(warm.and_then(|run| run.get("prefill_tps")).and_then(serde_json::Value::as_f64)),
                performance_tps(warm.and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64)),
            )
        })
        .unwrap_or_else(|| "No benchmark history yet.".to_string());
    let latest_tune = tune.first();
    let tune_line = latest_tune
        .map(|entry| {
            let round = entry.get("round").and_then(serde_json::Value::as_str).unwrap_or("tune");
            let settings = performance_settings(entry.get("best").or_else(|| entry.get("settings")));
            if settings.is_empty() {
                format!("Latest tune: {round}")
            } else {
                format!("Latest tune: {round} · {settings}")
            }
        })
        .unwrap_or_else(|| "No tune history yet.".to_string());
    summary.set_text(&format!(
        "Service: {} · Active model: {}\n{latest_line}\n{tune_line}",
        if healthy { "healthy" } else { "stopped" },
        active
    ));
    status.set_text(if healthy { "" } else { "Local llama-server is not healthy; start it before benchmarking." });

    let mut heading = |text: &str| {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.add_css_class("heading");
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&label));
        list.append(&row);
    };
    heading("Recent benchmarks");
    if benchmarks.is_empty() {
        let label = gtk::Label::new(Some("No benchmark history yet."));
        label.set_xalign(0.0);
        label.add_css_class("dim-label");
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&label));
        list.append(&row);
    }
    for entry in benchmarks.iter().take(10) {
        let model = entry.get("model").and_then(serde_json::Value::as_str).unwrap_or("unknown model");
        let at = entry.get("at").and_then(serde_json::Value::as_str).unwrap_or("");
        let cold = entry.get("cold");
        let warm = entry.get("warm");
        let title = format!("{model} · {at}");
        let meta = format!(
            "Cold {} prefill / {} decode · Warm {} prefill / {} decode",
            performance_tps(cold.and_then(|run| run.get("prefill_tps")).and_then(serde_json::Value::as_f64)),
            performance_tps(cold.and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64)),
            performance_tps(warm.and_then(|run| run.get("prefill_tps")).and_then(serde_json::Value::as_f64)),
            performance_tps(warm.and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64)),
        );
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let title = gtk::Label::new(Some(&title));
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.add_css_class("sortable");
        let meta = gtk::Label::new(Some(&meta));
        meta.set_xalign(0.0);
        meta.set_wrap(true);
        meta.add_css_class("dim-label");
        body.append(&title);
        body.append(&meta);
        row.set_child(Some(&body));
        list.append(&row);
    }
    heading("Recent tune rounds");
    if tune.is_empty() {
        let label = gtk::Label::new(Some("No tune history yet."));
        label.set_xalign(0.0);
        label.add_css_class("dim-label");
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&label));
        list.append(&row);
    }
    for entry in tune.iter().take(10) {
        let round = entry.get("round").and_then(serde_json::Value::as_str).unwrap_or("round");
        let at = entry.get("at").and_then(serde_json::Value::as_str).unwrap_or("");
        let settings = performance_settings(entry.get("best").or_else(|| entry.get("settings")));
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let title = gtk::Label::new(Some(&format!("{round} · {at}")));
        title.set_xalign(0.0);
        title.add_css_class("sortable");
        let meta = gtk::Label::new(Some(&settings));
        meta.set_xalign(0.0);
        meta.set_wrap(true);
        meta.add_css_class("dim-label");
        body.append(&title);
        body.append(&meta);
        row.set_child(Some(&body));
        list.append(&row);
    }
}

fn show_performance(parent: &impl IsA<gtk::Window>) {
    let dialog = adw::Window::builder()
        .title("Performance")
        .transient_for(parent)
        .default_width(760)
        .default_height(700)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "Benchmark the active llama.cpp model and review recent cold/warm runs and tune results. Benchmarking needs the local server healthy and no running chat.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let tokens = gtk::Entry::new();
    tokens.set_text("128");
    tokens.set_width_chars(6);
    tokens.set_tooltip_text(Some("Completion token budget (16–1024)"));
    let run = gtk::Button::with_label("Run benchmark");
    run.add_css_class("suggested-action");
    let refresh = gtk::Button::with_label("Refresh");
    controls.append(&tokens);
    controls.append(&run);
    controls.append(&refresh);
    content.append(&controls);
    let status = gtk::Label::new(Some(""));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    content.append(&status);
    let summary = gtk::Label::new(None);
    summary.set_xalign(0.0);
    summary.set_wrap(true);
    summary.set_selectable(true);
    content.append(&summary);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    content.append(&scroll);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);
    refresh_performance_view(&list, &summary, &status);

    let refresh_list = list.clone();
    let refresh_summary = summary.clone();
    let refresh_status = status.clone();
    refresh.connect_clicked(move |_| {
        refresh_performance_view(&refresh_list, &refresh_summary, &refresh_status);
    });
    let run_button = run.clone();
    let run_status = status.clone();
    let run_list = list.clone();
    run.connect_clicked(move |_| {
        let budget = tokens.text().to_string().parse::<u32>().unwrap_or(128).clamp(16, 1024).to_string();
        run_button.set_sensitive(false);
        run_status.set_text("Running benchmark…");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let args = ["bench", "--tokens", budget.as_str(), "--json"];
            let _ = sender.send(modelctl_json(&args));
        });
        let poll_button = run_button.clone();
        let poll_status = run_status.clone();
        let poll_summary = summary.clone();
        let poll_list = run_list.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
            match receiver.try_recv() {
                Ok(Ok(entry)) => {
                    let model = entry.get("model").and_then(serde_json::Value::as_str).unwrap_or("current model");
                    let cold = entry.get("cold").and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64);
                    let warm = entry.get("warm").and_then(|run| run.get("decode_tps")).and_then(serde_json::Value::as_f64);
                    poll_status.set_text(&format!(
                        "Benchmark complete: {model} · cold {} · warm {} decode",
                        performance_tps(cold),
                        performance_tps(warm)
                    ));
                    refresh_performance_view(&poll_list, &poll_summary, &poll_status);
                    poll_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
                Ok(Err(error)) => {
                    poll_status.set_text(&format!("Benchmark failed: {error}"));
                    poll_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    poll_status.set_text("Benchmark task stopped.");
                    poll_button.set_sensitive(true);
                    gtk::glib::ControlFlow::Break
                }
            }
        });
    });
    dialog.present();
}

fn model_compare_column(side: &harness_engine::compare::ModelCompareSide) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 4);
    body.set_margin_top(8);
    body.set_margin_bottom(8);
    body.set_margin_start(10);
    body.set_margin_end(10);
    let title = gtk::Label::new(Some(&side.alias));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("heading");
    let meta = gtk::Label::new(Some(&format!(
        "{} · {} · {}",
        side.quant.as_deref().unwrap_or("unknown quant"),
        human_bytes(side.size),
        side.architecture.as_deref().unwrap_or("unknown architecture")
    )));
    meta.set_xalign(0.0);
    meta.set_wrap(true);
    meta.add_css_class("dim-label");
    let metrics = gtk::Label::new(Some(&format!(
        "{} prompt / {} completion · {:.2}s",
        side.prompt_tokens.map(|value| value.to_string()).unwrap_or_else(|| "?".to_string()),
        side.completion_tokens.map(|value| value.to_string()).unwrap_or_else(|| "?".to_string()),
        side.wall_ms as f64 / 1000.0
    )));
    metrics.set_xalign(0.0);
    metrics.add_css_class("dim-label");
    let content = gtk::Label::new(Some(if side.content.is_empty() { "(empty response)" } else { side.content.as_str() }));
    content.set_xalign(0.0);
    content.set_wrap(true);
    content.set_selectable(true);
    content.set_margin_top(6);
    body.append(&title);
    body.append(&meta);
    body.append(&metrics);
    body.append(&content);
    scroll.set_child(Some(&body));
    scroll
}

fn show_model_compare(parent: &impl IsA<gtk::Window>, state: Rc<RefCell<AppState>>) {
    let dialog = adw::Window::builder()
        .title("Compare local models")
        .transient_for(parent)
        .default_width(1220)
        .default_height(820)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let intro = gtk::Label::new(Some(
        "The same prompt runs on two local models sequentially. llama-server is restarted for each model and the originally selected model is restored afterward.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);

    let list_value = modelctl_json(&["list"]).ok();
    let models: Vec<(String, String)> = list_value
        .as_ref()
        .and_then(|value| value.get("models"))
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let path = entry.get("path").and_then(serde_json::Value::as_str)?;
                    let alias = entry
                        .get("alias")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(path);
                    Some((path.to_string(), alias.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let selected_path = list_value
        .as_ref()
        .and_then(|value| value.pointer("/selected/path"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            list_value
                .as_ref()
                .and_then(|value| value.get("models"))
                .and_then(serde_json::Value::as_array)
                .and_then(|items| {
                    items.iter().find_map(|entry| {
                        entry
                            .get("selected")
                            .and_then(serde_json::Value::as_bool)
                            .filter(|selected| *selected)
                            .and_then(|_| entry.get("path"))
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string)
                    })
                })
        });
    let selector = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let left_combo = gtk::ComboBoxText::new();
    let right_combo = gtk::ComboBoxText::new();
    for (path, alias) in &models {
        left_combo.append(Some(path), alias);
        right_combo.append(Some(path), alias);
    }
    let left_initial = selected_path.clone().or_else(|| models.first().map(|model| model.0.clone()));
    left_combo.set_active_id(left_initial.as_deref());
    let right_initial = models
        .iter()
        .map(|model| model.0.clone())
        .find(|path| Some(path) != left_initial.as_ref());
    right_combo.set_active_id(right_initial.as_deref());
    let left_label = gtk::Label::new(Some("Left"));
    left_label.add_css_class("dim-label");
    let right_label = gtk::Label::new(Some("Right"));
    right_label.add_css_class("dim-label");
    selector.append(&left_label);
    selector.append(&left_combo);
    selector.append(&right_label);
    selector.append(&right_combo);
    let max_entry = gtk::Entry::new();
    max_entry.set_text("512");
    max_entry.set_width_chars(6);
    max_entry.set_tooltip_text(Some("Maximum generated tokens (16–4096)"));
    let max_label = gtk::Label::new(Some("Max tokens"));
    max_label.add_css_class("dim-label");
    selector.append(&max_label);
    selector.append(&max_entry);
    content.append(&selector);

    let prompt_label = gtk::Label::new(Some("Prompt"));
    prompt_label.set_xalign(0.0);
    prompt_label.add_css_class("dim-label");
    content.append(&prompt_label);
    let prompt = gtk::TextView::new();
    prompt.set_wrap_mode(gtk::WrapMode::WordChar);
    let prompt_scroll = gtk::ScrolledWindow::builder()
        .child(&prompt)
        .min_content_height(90)
        .build();
    content.append(&prompt_scroll);
    let run = gtk::Button::with_label("Run comparison");
    run.add_css_class("suggested-action");
    run.set_halign(gtk::Align::Start);
    content.append(&run);
    let status = gtk::Label::new(Some(if models.len() < 2 {
        "Install at least two local models to compare."
    } else {
        ""
    }));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    content.append(&status);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_vexpand(true);
    paned.set_position(600);
    content.append(&paned);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);

    let run_dialog = dialog.clone();
    let run_state = state.clone();
    let run_button = run.clone();
    let run_status = status.clone();
    let run_paned = paned.clone();
    let run_left = left_combo.clone();
    let run_right = right_combo.clone();
    let run_prompt = prompt.buffer().clone();
    let run_max = max_entry.clone();
    run.connect_clicked(move |_| {
        if run_state.borrow().busy {
            run_status.set_text("Stop the running chat before comparing models.");
            return;
        }
        let left = run_left.active_id().unwrap_or_default().to_string();
        let right = run_right.active_id().unwrap_or_default().to_string();
        let prompt = run_prompt.text(&run_prompt.start_iter(), &run_prompt.end_iter(), true).to_string();
        if left.is_empty() || right.is_empty() {
            run_status.set_text("Choose two installed models.");
            return;
        }
        if left == right {
            run_status.set_text("Choose two different models.");
            return;
        }
        if prompt.trim().is_empty() {
            run_status.set_text("Write a prompt first.");
            return;
        }
        let max_tokens = run_max.text().to_string().parse::<u32>().unwrap_or(512).clamp(16, 4096);
        let confirm = adw::MessageDialog::new(
            Some(&run_dialog),
            Some("Compare local models?"),
            Some("llama-server will restart for each model, then restore the originally selected model. Do not send chats while this runs."),
        );
        confirm.add_response("cancel", "Cancel");
        confirm.add_response("run", "Run comparison");
        confirm.set_response_appearance("run", adw::ResponseAppearance::Suggested);
        let confirm_state = run_state.clone();
        let confirm_button = run_button.clone();
        let confirm_status = run_status.clone();
        let confirm_paned = run_paned.clone();
        confirm.connect_response(None, move |_, response| {
            if response != "run" {
                return;
            }
            confirm_button.set_sensitive(false);
            confirm_status.set_text("Comparing models; llama-server is restarting for each run…");
            let runtime = {
                let st = confirm_state.borrow();
                st.runtime.clone()
            };
            let (sender, receiver) = std::sync::mpsc::channel();
            let left_job = left.clone();
            let right_job = right.clone();
            let prompt_job = prompt.clone();
            runtime.spawn(async move {
                let _ = sender.send(harness_engine::compare::compare_models(
                    &left_job,
                    &right_job,
                    &prompt_job,
                    Some(max_tokens),
                ).await);
            });
            let poll_button = confirm_button.clone();
            let poll_status = confirm_status.clone();
            let poll_paned = confirm_paned.clone();
            gtk::glib::timeout_add_local(Duration::from_millis(200), move || {
                match receiver.try_recv() {
                    Ok(Ok(result)) => {
                        let left = model_compare_column(&result.left);
                        let right = model_compare_column(&result.right);
                        poll_paned.set_start_child(Some(&left));
                        poll_paned.set_end_child(Some(&right));
                        poll_status.set_text(if result.original_restored {
                            "Comparison complete. Original model selection restored."
                        } else {
                            "Comparison complete, but the original model selection could not be restored."
                        });
                        if let Some(error) = &result.restore_error {
                            poll_status.set_text(&format!("{} {error}", poll_status.text()));
                        }
                        poll_button.set_sensitive(true);
                        gtk::glib::ControlFlow::Break
                    }
                    Ok(Err(error)) => {
                        poll_status.set_text(&format!("Comparison failed: {error:#}"));
                        poll_button.set_sensitive(true);
                        gtk::glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        poll_status.set_text("Comparison task stopped.");
                        poll_button.set_sensitive(true);
                        gtk::glib::ControlFlow::Break
                    }
                }
            });
        });
        confirm.present();
    });
    if models.len() >= 2 {
        run.set_sensitive(true);
    } else {
        run.set_sensitive(false);
    }
    dialog.present();
}

fn loop_kind_label(kind: &str) -> &'static str {
    match kind {
        "repeated_tool" => "Repeated tool call",
        "read_loop" => "Repeated file read",
        "assistant_repetition" => "Repeated model output",
        "tool_result_get" => "Repeated stored tool retrieval",
        _ => "Agent loop",
    }
}

fn loop_advice(kind: &str) -> &'static str {
    match kind {
        "repeated_tool" | "read_loop" => {
            "The model is retrying the same reasoning step rather than making progress. Lower effort one step, use the Lean tool profile, narrow the request, or start a new chat. Raise max steps only if the task genuinely needs more steps."
        }
        "assistant_repetition" => {
            "The model repeated its own generated text. Lower effort, check that the output token budget is not too small, or switch to another model."
        }
        "tool_result_get" => {
            "The model kept retrieving stored tool results. Start a fresh chat, reduce context, or avoid continuing a very long tool trace."
        }
        _ => {
            "Review the prompt and current settings, then start a new chat if the guard keeps firing. The guard stops retries before the model burns the full step budget."
        }
    }
}

fn show_loop_diagnostics(
    parent: &impl IsA<gtk::Window>,
    state: Rc<RefCell<AppState>>,
    settings_button: Option<gtk::Button>,
) {
    let (diagnostic, model, effort, tool_profile, permission, plan, teamwork, orchestrator, show_tool_calls) = {
        let st = state.borrow();
        (
            st.loop_diagnostic.clone(),
            st.model.clone(),
            st.reasoning_effort.clone(),
            st.tool_profile.clone(),
            st.permission_mode.clone(),
            st.plan_mode,
            st.teamwork,
            st.orchestrator,
            st.show_tool_calls,
        )
    };
    let mode = if orchestrator {
        agent::AgentMode::Orchestrator
    } else {
        agent::AgentMode::Chat
    };
    let defaults = harness_engine::agent::SessionTunables::for_mode(mode);
    let overrides = harness_engine::tunables::load("vega");
    let max_steps = overrides.max_steps.unwrap_or(defaults.max_steps);
    let max_tokens = overrides
        .max_tokens
        .map(|value| value.to_string())
        .unwrap_or_else(|| "Auto".to_string());
    let mode_label = if orchestrator {
        "Orchestrator"
    } else if plan {
        "Plan"
    } else {
        "Chat"
    };

    let dialog = adw::Window::builder()
        .title("Loop diagnostics")
        .transient_for(parent)
        .default_width(720)
        .default_height(620)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let heading = gtk::Label::new(Some(if diagnostic.is_some() {
        "Loop detected"
    } else {
        "No loop detected"
    }));
    heading.set_xalign(0.0);
    heading.add_css_class("title-2");
    content.append(&heading);

    let (kind_label, detail_text, advice) = match &diagnostic {
        Some(report) => (
            loop_kind_label(&report.kind),
            report.detail.clone(),
            loop_advice(&report.kind),
        ),
        None => (
            "No loop guard event yet",
            "The guard has not fired in this chat. It reacts to repeated identical tool calls, repeated reads of the same path, repeated stored-result retrieval, and repeated model output.".to_string(),
            loop_advice("unknown"),
        ),
    };
    let kind = gtk::Label::new(Some(kind_label));
    kind.set_xalign(0.0);
    kind.set_wrap(true);
    kind.add_css_class("heading");
    content.append(&kind);
    let detail = gtk::Label::new(Some(&detail_text));
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_selectable(true);
    content.append(&detail);

    detail_heading(&content, "Current settings");
    detail_row(&content, "Model", if model.trim().is_empty() { "not connected" } else { &model });
    detail_row(&content, "Effort", &effort);
    detail_row(&content, "Tool profile", &tool_profile);
    detail_row(&content, "Permission", &permission);
    detail_row(
        &content,
        "Mode",
        &format!(
            "{mode_label}{}{}",
            if teamwork { " · teamwork" } else { "" },
            if show_tool_calls { " · tool calls shown" } else { " · tool calls hidden" }
        ),
    );
    detail_row(&content, "Max steps", &max_steps.to_string());
    detail_row(&content, "Max output tokens", &max_tokens);

    detail_heading(&content, "What to try");
    let advice_label = gtk::Label::new(Some(advice));
    advice_label.set_xalign(0.0);
    advice_label.set_wrap(true);
    advice_label.set_selectable(true);
    content.append(&advice_label);
    let note = gtk::Label::new(Some(
        "Changing settings affects the next message, not the interrupted run. Start a new chat if the old loop context keeps the model stuck.",
    ));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("dim-label");
    content.append(&note);

    let copy_text = format!(
        "Vega loop diagnostics\nKind: {kind_label}\nDetail: {detail_text}\nModel: {model}\nEffort: {effort}\nTool profile: {tool_profile}\nPermission: {permission}\nMode: {mode_label}\nTeamwork: {teamwork}\nTool calls shown: {show_tool_calls}\nMax steps: {max_steps}\nMax output tokens: {max_tokens}\nAdvice: {advice}\n"
    );
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let copy = gtk::Button::with_label("Copy diagnostics");
    let copy_button = copy.clone();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&copy_text);
        }
        copy_button.set_tooltip_text(Some("Copied"));
    });
    buttons.append(&copy);
    if let Some(settings_button) = settings_button {
        let open = gtk::Button::with_label("Open settings");
        open.add_css_class("suggested-action");
        let close_dialog = dialog.clone();
        open.connect_clicked(move |_| {
            close_dialog.close();
            settings_button.emit_clicked();
        });
        buttons.append(&open);
    }
    content.append(&buttons);

    let scroll = gtk::ScrolledWindow::builder()
        .child(&content)
        .vexpand(true)
        .build();
    dialog.set_content(Some(&scroll));
    attach_close_header(&dialog);
    dialog.present();
}

fn provider_manager_ui(state: &Rc<RefCell<AppState>>) -> Rc<harness_gtk::provider::ProviderManagerUi> {
    let runtime = state.borrow().runtime.clone();
    let refresh_state = state.clone();
    Rc::new(harness_gtk::provider::ProviderManagerUi {
        path: vega_registry_path(),
        discover: Rc::new(move |base: &str, key: Option<&str>| {
            runtime.block_on(provider_manager::discover(base, key))
        }),
        on_changed: Rc::new(move || {
            let profiles = load_vega_profiles();
            refresh_state.borrow_mut().profiles = profiles;
            refresh_remote_profile_combo(&refresh_state);
        }),
    })
}

fn show_provider_manager(parent: &impl IsA<gtk::Window>, state: &Rc<RefCell<AppState>>) {
    harness_gtk::provider::show_provider_manager(parent, &provider_manager_ui(state));
}

fn start_download_monitor(
    dialog: adw::Window,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    cancel: gtk::Button,
) {
    gtk::glib::timeout_add_seconds_local(1, move || {
        if !dialog.is_visible() { return gtk::glib::ControlFlow::Break; }
        match modelctl_json(&["download-status"]) {
            Ok(data) => {
                let state = data.get("state").and_then(|value| value.as_str()).unwrap_or("idle");
                let downloaded = data.get("downloaded").and_then(|value| value.as_u64()).unwrap_or(0);
                let total = data.get("total").and_then(|value| value.as_u64()).unwrap_or(0);
                let file = data.get("file").and_then(|value| value.as_str()).unwrap_or("model");
                let fraction = if total > 0 { downloaded as f64 / total as f64 } else { 0.0 };
                progress.set_fraction(fraction.clamp(0.0, 1.0));
                progress.set_text(Some(&format!("{:.1}%", fraction * 100.0)));
                match state {
                    "downloading" => {
                        status.set_text(&format!("Downloading {file} — {:.2} GB / {:.2} GB", downloaded as f64 / 1_073_741_824.0, total as f64 / 1_073_741_824.0));
                        gtk::glib::ControlFlow::Continue
                    }
                    "complete" => {
                        status.set_text(&format!("Installed {file}. It is not loaded automatically."));
                        progress.set_fraction(1.0);
                        progress.set_text(Some("100%"));
                        cancel.set_visible(false);
                        gtk::glib::ControlFlow::Break
                    }
                    "cancelled" => {
                        status.set_text("Download cancelled.");
                        progress.set_fraction(0.0);
                        cancel.set_visible(false);
                        gtk::glib::ControlFlow::Break
                    }
                    "error" => {
                        let error = data.get("error").and_then(|value| value.as_str()).unwrap_or("download failed");
                        status.set_text(&format!("Download failed: {error}"));
                        cancel.set_visible(false);
                        gtk::glib::ControlFlow::Break
                    }
                    _ => gtk::glib::ControlFlow::Continue,
                }
            }
            Err(error) => {
                status.set_text(&format!("Download status error: {error}"));
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

fn show_hf_files(parent: &impl IsA<gtk::Window>, repo: &str) {
    let dialog = adw::Window::builder().title(format!("Files — {repo}")).transient_for(parent).default_width(650).default_height(540).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_top(10); content.set_margin_bottom(10); content.set_margin_start(12); content.set_margin_end(12);
    let status = gtk::Label::new(Some("Loading files…")); status.set_xalign(0.0); content.append(&status);
    let progress = gtk::ProgressBar::new();
    progress.set_show_text(true);
    progress.set_visible(false);
    content.append(&progress);
    let cancel = gtk::Button::with_label("Cancel download");
    cancel.add_css_class("destructive-action");
    cancel.set_visible(false);
    content.append(&cancel);
    let status_cancel = status.clone();
    let progress_cancel = progress.clone();
    let cancel_clone = cancel.clone();
    cancel.connect_clicked(move |_| {
        match modelctl_json(&["download-cancel"]) {
            Ok(_) => status_cancel.set_text("Download cancelled."),
            Err(error) => status_cancel.set_text(&format!("Cancel failed: {error}")),
        }
        progress_cancel.set_fraction(0.0);
        cancel_clone.set_visible(false);
    });
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    content.append(&scroll);
    toolbar.set_content(Some(&content));
    dialog.set_content(Some(&toolbar));
    dialog.present();
    match modelctl_json(&["files", repo]) {
        Ok(data) => {
            status.set_text("Choose a GGUF file, then click Download.");
            for file in data.get("files").and_then(|value| value.as_array()).into_iter().flatten() {
                let name = file.get("name").and_then(|value| value.as_str()).unwrap_or("").to_string();
                let size = file.get("size").and_then(|value| value.as_u64()).unwrap_or(0);
                let row = gtk::ListBoxRow::new();
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let label = gtk::Label::new(Some(&format!("{name}  ·  {:.1} GB", size as f64 / 1_073_741_824.0)));
                label.set_xalign(0.0); label.set_hexpand(true); label.set_selectable(true);
                let install = gtk::Button::with_label("Download");
                install.add_css_class("suggested-action");
                let repo_name = repo.to_string();
                let file_name = name.clone();
                let status_install = status.clone();
                let progress_install = progress.clone();
                let cancel_install = cancel.clone();
                let dialog_install = dialog.clone();
                install.connect_clicked(move |_| {
                    status_install.set_text(&format!("Starting download of {file_name}…"));
                    match modelctl_json(&["install", &repo_name, &file_name]) {
                        Ok(_) => {
                            progress_install.set_visible(true);
                            progress_install.set_fraction(0.0);
                            progress_install.set_text(Some("0%"));
                            cancel_install.set_visible(true);
                            status_install.set_text("Download started.");
                            start_download_monitor(dialog_install.clone(), status_install.clone(), progress_install.clone(), cancel_install.clone());
                        }
                        Err(error) => status_install.set_text(&format!("Install failed: {error}")),
                    }
                });
                line.append(&label); line.append(&install);
                row.set_child(Some(&line)); list.append(&row);
            }
        }
        Err(error) => status.set_text(&format!("Files error: {error}")),
    }
}

fn show_hf_search(parent: &impl IsA<gtk::Window>, data: &serde_json::Value) {
    let dialog = adw::Window::builder().title("Hugging Face GGUF").transient_for(parent).default_width(700).default_height(560).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let list = gtk::ListBox::new();
    for item in data.get("results").and_then(|value| value.as_array()).into_iter().flatten() {
        let repo = item.get("id").and_then(|value| value.as_str()).unwrap_or("").to_string();
        let downloads = item.get("downloads").and_then(|value| value.as_u64()).unwrap_or(0);
        let row = gtk::ListBoxRow::new();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let label = gtk::Label::new(Some(&format!("{repo}  ·  {downloads} downloads")));
        label.set_xalign(0.0); label.set_hexpand(true); label.set_selectable(true);
        let files = gtk::Button::with_label("Files");
        let dialog_files = dialog.clone();
        let repo_files = repo.clone();
        files.connect_clicked(move |_| show_hf_files(&dialog_files, &repo_files));
        line.append(&label); line.append(&files);
        row.set_child(Some(&line)); list.append(&row);
    }
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    toolbar.set_content(Some(&scroll));
    dialog.set_content(Some(&toolbar));
    dialog.present();
}

fn document_relative_path(workspace: &Path, path: &str) -> String {
    Path::new(path)
        .strip_prefix(workspace)
        .unwrap_or_else(|_| Path::new(path))
        .to_string_lossy()
        .to_string()
}

fn document_report_text(report: &harness_engine::documents::IndexReport) -> String {
    let mut text = format!(
        "Indexed {} · unchanged {} · removed {} · {} chunk(s).",
        report.indexed, report.unchanged, report.removed, report.chunks
    );
    if !report.errors.is_empty() {
        text.push_str(&format!(" Errors: {}", report.errors.join("; ")));
    }
    text
}

enum VegaDocumentAction {
    Add { source: PathBuf, include_code: bool },
    Remove { source: PathBuf },
    Reindex,
}

enum VegaDocumentEvent {
    Progress(harness_engine::documents::IndexProgress),
    Finished(std::result::Result<harness_engine::documents::IndexReport, String>),
}

fn run_document_action(
    data: PathBuf,
    workspace: PathBuf,
    list: gtk::ListBox,
    status: gtk::Label,
    action: VegaDocumentAction,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let progress_sender = sender.clone();
    let thread_data = data.clone();
    let thread_workspace = workspace.clone();
    std::thread::spawn(move || {
        let mut progress = |value: &harness_engine::documents::IndexProgress| {
            let _ = progress_sender.send(VegaDocumentEvent::Progress(value.clone()));
        };
        let result = match action {
            VegaDocumentAction::Add { source, include_code } => {
                harness_engine::documents::add_source_with_progress(
                    &thread_data,
                    &thread_workspace,
                    &source,
                    include_code,
                    &mut progress,
                )
            }
            VegaDocumentAction::Remove { source } => {
                harness_engine::documents::remove_source_with_progress(
                    &thread_data,
                    &thread_workspace,
                    &source,
                    &mut progress,
                )
            }
            VegaDocumentAction::Reindex => harness_engine::documents::reindex_with_progress(
                &thread_data,
                &thread_workspace,
                &mut progress,
            ),
        };
        let _ = sender.send(VegaDocumentEvent::Finished(
            result.map_err(|error| format!("{error:#}")),
        ));
    });
    gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
        let mut finished = false;
        loop {
            match receiver.try_recv() {
                Ok(VegaDocumentEvent::Progress(progress)) => {
                    let current = if progress.current.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", document_relative_path(&workspace, &progress.current))
                    };
                    let text = if progress.total == 0 {
                        progress.current
                    } else {
                        format!("Indexing {}/{}{}", progress.processed, progress.total, current)
                    };
                    status.set_text(&text);
                }
                Ok(VegaDocumentEvent::Finished(result)) => {
                    let text = match result {
                        Ok(report) => document_report_text(&report),
                        Err(error) => format!("Document operation failed: {error}"),
                    };
                    refresh_documents_panel(&data, &workspace, &list, &status);
                    status.set_text(&text);
                    finished = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return gtk::glib::ControlFlow::Break;
                }
            }
        }
        if finished {
            gtk::glib::ControlFlow::Break
        } else {
            gtk::glib::ControlFlow::Continue
        }
    });
}

fn refresh_documents_panel(
    data: &Path,
    workspace: &Path,
    list: &gtk::ListBox,
    status: &gtk::Label,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let sources = harness_engine::documents::list_sources(data, workspace).unwrap_or_default();
    let files = harness_engine::documents::list_files(data, workspace).unwrap_or_default();
    if sources.is_empty() {
        let empty = gtk::Label::new(Some("No document sources yet. Add a file or folder."));
        empty.set_xalign(0.0);
        empty.set_margin_top(8);
        empty.set_margin_bottom(8);
        empty.add_css_class("dim-label");
        list.append(&empty);
    }
    for source in &sources {
        let row = gtk::ListBoxRow::new();
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        body.set_margin_top(6);
        body.set_margin_bottom(6);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let label = gtk::Label::new(Some(&format!(
            "{}  ({})",
            document_relative_path(workspace, &source.path),
            source.kind
        )));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_wrap(true);
        label.set_selectable(true);
        let remove = gtk::Button::with_label("Remove");
        remove.add_css_class("flat");
        let remove_data = data.to_path_buf();
        let remove_workspace = workspace.to_path_buf();
        let remove_path = source.path.clone();
        let remove_list = list.clone();
        let remove_status = status.clone();
        remove.connect_clicked(move |_| {
            run_document_action(
                remove_data.clone(),
                remove_workspace.clone(),
                remove_list.clone(),
                remove_status.clone(),
                VegaDocumentAction::Remove {
                    source: PathBuf::from(remove_path.clone()),
                },
            );
        });
        body.append(&label);
        body.append(&remove);
        row.set_child(Some(&body));
        list.append(&row);
    }
    if !sources.is_empty() {
        let heading = gtk::Label::new(Some("Indexed files"));
        heading.set_xalign(0.0);
        heading.set_margin_top(10);
        heading.set_margin_start(8);
        heading.add_css_class("heading");
        list.append(&heading);
    }
    let chunks: usize = files.iter().map(|file| file.chunks).sum();
    for file in &files {
        let row = gtk::ListBoxRow::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
        body.set_margin_top(5);
        body.set_margin_bottom(5);
        body.set_margin_start(8);
        body.set_margin_end(8);
        let label = gtk::Label::new(Some(&format!(
            "{}  · {} chunk(s)",
            document_relative_path(workspace, &file.path),
            file.chunks
        )));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_selectable(true);
        body.append(&label);
        if let Some(error) = &file.error {
            let error_label = gtk::Label::new(Some(error));
            error_label.set_xalign(0.0);
            error_label.set_wrap(true);
            error_label.add_css_class("dim-label");
            body.append(&error_label);
        }
        row.set_child(Some(&body));
        list.append(&row);
    }
    if files.is_empty() {
        let empty = gtk::Label::new(Some("No files indexed yet."));
        empty.set_xalign(0.0);
        empty.set_margin_start(8);
        empty.add_css_class("dim-label");
        list.append(&empty);
    }
    status.set_text(&format!(
        "{} source(s) · {} indexed file(s) · {} chunk(s)",
        sources.len(),
        files.len(),
        chunks
    ));
}

fn show_documents(parent: &impl IsA<gtk::Window>, state: Rc<RefCell<AppState>>) {
    let (data, workspace) = {
        let st = state.borrow();
        (st.data.clone(), st.workspace.clone())
    };
    let dialog = adw::Window::builder()
        .title(format!("Documents — {}", workspace.display()))
        .transient_for(parent)
        .default_width(720)
        .default_height(560)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);

    let intro = gtk::Label::new(Some(
        "Only files and folders you add are indexed. The index stays local; retrieved passages are sent as untrusted reference text.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim-label");
    content.append(&intro);

    let enabled = gtk::CheckButton::with_label("Use documents in chat");
    enabled.set_active(state.borrow().documents);
    let enabled_state = state.clone();
    enabled.connect_toggled(move |button| {
        enabled_state.borrow_mut().documents = button.is_active();
        save_agent_settings(&enabled_state);
    });
    content.append(&enabled);

    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let add_file = gtk::Button::with_label("Add file…");
    let add_folder = gtk::Button::with_label("Add folder…");
    let add_code_folder = gtk::Button::with_label("Add code folder…");
    let reindex = gtk::Button::with_label("Reindex");
    let status = gtk::Label::new(Some(""));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    controls.append(&add_file);
    controls.append(&add_folder);
    controls.append(&add_code_folder);
    controls.append(&reindex);
    content.append(&controls);
    content.append(&status);
    content.append(&scroll);

    let file_data = data.clone();
    let file_workspace = workspace.clone();
    let file_list = list.clone();
    let file_status = status.clone();
    let file_parent = dialog.clone();
    add_file.connect_clicked(move |_| {
        let chooser = gtk::FileChooserNative::builder()
            .title("Add document file")
            .transient_for(&file_parent)
            .action(gtk::FileChooserAction::Open)
            .build();
        let choose_data = file_data.clone();
        let choose_workspace = file_workspace.clone();
        let choose_list = file_list.clone();
        let choose_status = file_status.clone();
        chooser.connect_response(move |chooser, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    run_document_action(
                        choose_data.clone(),
                        choose_workspace.clone(),
                        choose_list.clone(),
                        choose_status.clone(),
                        VegaDocumentAction::Add { source: path, include_code: true },
                    );
                }
            }
            chooser.destroy();
        });
        chooser.show();
    });

    let folder_data = data.clone();
    let folder_workspace = workspace.clone();
    let folder_list = list.clone();
    let folder_status = status.clone();
    let folder_parent = dialog.clone();
    add_folder.connect_clicked(move |_| {
        let chooser = gtk::FileChooserNative::builder()
            .title("Add document folder")
            .transient_for(&folder_parent)
            .action(gtk::FileChooserAction::SelectFolder)
            .build();
        let choose_data = folder_data.clone();
        let choose_workspace = folder_workspace.clone();
        let choose_list = folder_list.clone();
        let choose_status = folder_status.clone();
        chooser.connect_response(move |chooser, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    run_document_action(
                        choose_data.clone(),
                        choose_workspace.clone(),
                        choose_list.clone(),
                        choose_status.clone(),
                        VegaDocumentAction::Add { source: path, include_code: false },
                    );
                }
            }
            chooser.destroy();
        });
        chooser.show();
    });

    let code_data = data.clone();
    let code_workspace = workspace.clone();
    let code_list = list.clone();
    let code_status = status.clone();
    let code_parent = dialog.clone();
    add_code_folder.connect_clicked(move |_| {
        let chooser = gtk::FileChooserNative::builder()
            .title("Add code folder")
            .transient_for(&code_parent)
            .action(gtk::FileChooserAction::SelectFolder)
            .build();
        let choose_data = code_data.clone();
        let choose_workspace = code_workspace.clone();
        let choose_list = code_list.clone();
        let choose_status = code_status.clone();
        chooser.connect_response(move |chooser, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = chooser.file().and_then(|file| file.path()) {
                    run_document_action(
                        choose_data.clone(),
                        choose_workspace.clone(),
                        choose_list.clone(),
                        choose_status.clone(),
                        VegaDocumentAction::Add { source: path, include_code: true },
                    );
                }
            }
            chooser.destroy();
        });
        chooser.show();
    });

    let reindex_data = data.clone();
    let reindex_workspace = workspace.clone();
    let reindex_list = list.clone();
    let reindex_status = status.clone();
    reindex.connect_clicked(move |_| {
        run_document_action(
            reindex_data.clone(),
            reindex_workspace.clone(),
            reindex_list.clone(),
            reindex_status.clone(),
            VegaDocumentAction::Reindex,
        );
    });

    refresh_documents_panel(&data, &workspace, &list, &status);
    dialog.set_content(Some(&content));
    attach_close_header(&dialog);
    dialog.present();
}

fn refresh_git_repository_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let repositories = harness_engine::permissions::git_repositories();
    if repositories.is_empty() {
        let row = adw::ActionRow::new();
        row.set_title("No repositories allowed");
        row.set_subtitle("Git add, commit and push are blocked until a repository is added.");
        list.append(&row);
        return;
    }
    for repository in repositories {
        let row = adw::ActionRow::new();
        row.set_title(&repository);
        row.set_subtitle_selectable(true);
        let remove = gtk::Button::from_icon_name("user-trash-symbolic");
        remove.set_tooltip_text(Some("Remove repository permission"));
        remove.add_css_class("flat");
        let list_remove = list.clone();
        let repository_remove = repository.clone();
        remove.connect_clicked(move |_| {
            let _ = harness_engine::permissions::remove_git_repository(Path::new(&repository_remove));
            refresh_git_repository_list(&list_remove);
        });
        row.add_suffix(&remove);
        list.append(&row);
    }
}

fn main() -> anyhow::Result<()> {
    // Keep Vega's sessions and workspaces out of Altair's shared data tree.
    std::env::set_var("HARNESS_DATA_NAMESPACE", "sirius-harness/vega");
    std::env::set_var("HARNESS_APP_PROFILE", "vega");
    let runtime = Arc::new(Runtime::new()?);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    // Home is the user's home, not the launch directory.
    let base = home.clone();
    let data = harness_engine::data_root();
    let work_file = harness_engine::config_home().join("sirius-harness/gtk-work.json");
    let (initial_work, initial_show_tool_calls, initial_collapse, saved_workspace, initial_composer, saved_open_workspaces) = load_work_settings(&work_file);
    let agent_file = harness_engine::config_home().join("sirius-harness/gtk-agent.json");
    let (
        initial_effort,
        initial_tool_profile,
        initial_permission,
        initial_teamwork,
        initial_web_research,
        initial_documents,
    ) =
        load_agent_settings(&agent_file);
    let ws_list = runtime.block_on(workspaces::list(&data, &base)).unwrap_or_default();
    let home_ws = workspaces::home_workspace(&base);
    let workspace = saved_workspace.as_deref()
        .and_then(|id| ws_list.iter().find(|item| item.id == id))
        .cloned()
        .unwrap_or(home_ws);
    let workspace_id = workspace.id.clone();
    let workspace = PathBuf::from(&workspace.path);
    let mut open_workspaces: Vec<String> = saved_open_workspaces
        .into_iter()
        .filter(|id| ws_list.iter().any(|item| &item.id == id))
        .collect();
    if !open_workspaces.iter().any(|id| id == &workspace_id) {
        open_workspaces.push(workspace_id.clone());
    }
    let config_home = harness_engine::config_home();
    provider_manager::preload_keychain(&vega_registry_path());
    let _ = plugins::bootstrap_bundled();
    let update_report = match runtime.block_on(plugins::auto_update()) {
        Ok(report) => Some(report),
        Err(error) => { eprintln!("startup update check failed: {error:#}"); None }
    };
    let mcp_path = std::env::var_os("HARNESS_MCP_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".harness/mcp.json"));
    if !mcp_path.is_file() {
        if let Some(parent) = mcp_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&mcp_path, "{\"servers\":[]}\n");
    }
    let loaded_mcp = if mcp_path.is_file() { runtime.block_on(mcp::load(&mcp_path)).ok() } else { None };
    let (mcp_servers, mcp_failures) = match loaded_mcp { Some(load) => (Arc::new(load.servers), load.failures), None => (Arc::new(Vec::new()), Vec::new()) };
    let tasks = runtime.block_on(automations::load(&data.join("automations.json"))).unwrap_or_default();
    let skills = agent::load_skills(&workspace);
    let plugins = Arc::new(plugins::load_installed().unwrap_or_default());
    let disabled_file = config_home.join("sirius-harness/gtk-disabled.json");
    let disabled_value = std::fs::read_to_string(&disabled_file).ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let disabled_skills: HashSet<String> = disabled_value.get("skills").and_then(|value| value.as_array()).into_iter().flatten().filter_map(|value| value.as_str().map(str::to_string)).collect();
    let disabled_plugins: HashSet<String> = disabled_value.get("plugins").and_then(|value| value.as_array()).into_iter().flatten().filter_map(|value| value.as_str().map(str::to_string)).collect();
    let orchestrator = harness_engine::agent::AgentMode::load() == harness_engine::agent::AgentMode::Orchestrator;
    let (tx, rx) = unbounded_channel();
    let endpoint = std::env::var("HARNESS_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:8080".into());
    let configured_model = std::env::var("HARNESS_MODEL").unwrap_or_default();
    // The model service starts on demand, so on a cold start it is not up yet
    // when the window is built. Probe, and when that fails fall back to the
    // selected model's alias so Send waits for the service instead of claiming
    // no model exists. The acquire thread below reports readiness.
    let probed = runtime
        .block_on(harness_engine::governor::probe_model(&endpoint, &configured_model))
        .ok()
        .map(|info| info.model);
    let selected_alias = std::fs::read_to_string(config_home.join("sirius-harness/selected-model.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.get("alias").and_then(|alias| alias.as_str()).map(str::to_string));
    let (model, model_pending) = match probed {
        Some(name) => (name, false),
        None => (selected_alias.unwrap_or_else(|| configured_model.clone()), true),
    };
    let profiles = load_vega_profiles();
    let mut remote = load_remote_settings();
    if !remote.profile.trim().is_empty() && !profiles.iter().any(|entry| entry.name == remote.profile) {
        remote.profile.clear();
    }
    let remote_enabled = harness_engine::providers::remote_opt_in();
    let interface_settings = gtk::gio::Settings::new("org.gnome.desktop.interface");
    let state = Rc::new(RefCell::new(AppState {
        runtime, data, base: base.clone(), workspace, workspace_id, workspaces: ws_list, open_workspaces, composer_height: initial_composer, theme: Theme::System, custom_theme: None,
        interface_settings, theme_watchers_installed: Cell::new(false),
        endpoint,
        model,
        model_pending,
        remote,
        remote_enabled,
        profiles,
        remote_profile_combo: Cell::new(None),
        remote_profile_refreshing: Cell::new(false),
        session: None, sessions: Vec::new(), rx: Some(rx), tx, busy: false, tool_rows: Vec::new(), pending: None, approval_session: false, approval_auto: None, reasoning_row: None, loop_diagnostic: None, loop_banner: None, memory_profile: MemoryProfile::Default, memory_profile_session: None, memory_profile_switching: false, work_detail: initial_work, show_tool_calls: initial_show_tool_calls, collapse_work: initial_collapse, work_file: work_file.clone(), response_start: None, response_text: String::new(),
        mcp_path, mcp_servers, mcp_failures, tasks, search: String::new(),
        search_hits: HashMap::new(), search_key: String::new(), search_pending_key: String::new(),
        search_generation: 0, searching: false,
        cancel: None, task: None, selected: HashSet::new(),
        plugins, skills, disabled_skills, disabled_plugins, disabled_file, orchestrator, plan_mode: false,
        teamwork: initial_teamwork,
        web_research: initial_web_research,
        documents: initial_documents,
        reasoning_effort: initial_effort,
        tool_profile: initial_tool_profile,
        permission_mode: initial_permission.clone(),
        permission_saved: initial_permission,
        agent_file,
        attachments: Vec::new(), images: Vec::new(), subagents: Vec::new(),
    }));
    let tx_ready = state.borrow().tx.clone();
    {
        let (runtime, data) = { let st = state.borrow(); (st.runtime.clone(), st.data.clone()) };
        if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
            state.borrow_mut().sessions = sessions;
        }
    }

    let theme_file = config_home.join("sirius-harness/gtk-theme");
    let saved_theme = std::fs::read_to_string(&theme_file).ok().map(|value| value.trim().to_string());
    // A custom scheme is saved as "custom:<id>"; anything else names a built-in.
    let (initial_theme, initial_custom) = match saved_theme.as_deref() {
        Some(value) if value.starts_with("custom:") => {
            let id = value.trim_start_matches("custom:").to_string();
            if id.is_empty() { (Theme::System, None) } else { (Theme::Custom, Some(id)) }
        }
        other => (other.and_then(|value| match value {
            "light" => Some(Theme::Light), "dark" => Some(Theme::Dark), "sepia" => Some(Theme::Sepia), "solarized" => Some(Theme::Xterm), "solarized-light" | "golden-sand" | "golden_sand" => Some(Theme::SolarizedLight), "xterm" => Some(Theme::Xterm),
            "dracula" => Some(Theme::Dracula), "nord" => Some(Theme::Nord), "catppuccin-frappe" | "catppuccin" => Some(Theme::CatppuccinFrappe),
            "everblush" => Some(Theme::Everblush), "horizon" => Some(Theme::Horizon), "ir-black" => Some(Theme::IrBlack), "system" => Some(Theme::System), _ => None,
        }).unwrap_or(Theme::System), None),
    };
    state.borrow_mut().theme = initial_theme;
    state.borrow_mut().custom_theme = initial_custom.clone();
    let zoom_file = config_home.join("sirius-harness/gtk-zoom");
    let initial_zoom = std::fs::read_to_string(&zoom_file).ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .map(|value| value.clamp(80, 120))
        .unwrap_or(100);
    let theme_provider: Rc<RefCell<Option<gtk::CssProvider>>> = Rc::new(RefCell::new(None));
    let font_provider: Rc<RefCell<Option<gtk::CssProvider>>> = Rc::new(RefCell::new(None));
    let font_provider_start = font_provider.clone();

    let update_notice = update_report.clone();
    let state_lease = state.clone();
    let app = adw::Application::builder().application_id("org.siriusos.Vega").build();
    app.connect_activate(move |app| {
        // GTK is only initialised once the application runs, so the zoom has
        // to be applied here rather than before `app.run()`.
        apply_zoom(initial_zoom);
        // The chosen font was saved but never restored on launch, so it reset
        // to the default every time the app started.
        let font_file_start = harness_engine::config_home().join("sirius-harness/gtk-font");
        if font_file_start.is_file() {
            let (family, size) = load_font_file(&font_file_start);
            apply_font_file(&font_provider_start, &font_file_start, &family, size);
        }
        let window = adw::ApplicationWindow::builder().application(app).title("Vega").default_width(1100).default_height(760).build();
        if let Some(display) = gtk::gdk::Display::default() {
            let provider = gtk::CssProvider::new();
            provider.load_from_data("window.settings-window { background-color: #ffffff; color: #202020; } .settings-page { background-color: #ffffff; } window.settings-window headerbar { background-color: #ffffff; color: #202020; border-bottom: 1px solid #e0e0e0; box-shadow: none; } window.settings-window headerbar label, window.settings-window headerbar button { color: #202020; } .settings-page label, .settings-page .title, .settings-page .subtitle, .settings-page .heading, .settings-page .dim-label { color: #202020; } .settings-page entry, .settings-page spinbutton, .settings-page button { color: #202020; } popover, popover.background, popover contents, popover list, popover row { background-color: #ffffff; color: #202020; } popover label, popover button { color: #202020; } frame.model-active { border: 2px solid #3584e4; border-radius: 10px; background-color: alpha(#3584e4, 0.12); } label.active-badge { background-color: #3584e4; color: #ffffff; border-radius: 6px; padding: 2px 6px; } expander.tool-card { background-color: #f7f7f7; border: 1px solid #e2e2e2; border-radius: 8px; padding: 4px 8px; margin: 4px 12px; } frame.file-card { background-color: #f7f7f7; border: 1px solid #e2e2e2; border-radius: 8px; } expander.analysis-complete { border-bottom: 1px solid #dddddd; margin: 4px 12px 8px 12px; }");
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
            let workspace_provider = gtk::CssProvider::new();
            workspace_provider.load_from_data(".vega-workspace-tab-row { padding: 4px 8px; border-bottom: 1px solid alpha(@window_fg_color, 0.12); } .vega-workspace-tab { background-color: transparent; border-radius: 999px; padding: 1px 2px; } .vega-workspace-tab.active { background-color: alpha(@accent_bg_color, 0.22); } .vega-workspace-tab button { padding: 2px 6px; min-height: 0; }");
            gtk::style_context_add_provider_for_display(&display, &workspace_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
        }
        let active_panel: Rc<RefCell<Option<adw::Window>>> = Rc::new(RefCell::new(None));
        let harness_gtk::shell::ShellHeader {
            header,
            sidebar_toggle,
            chat_title,
            workspace_combo,
            add_workspace,
            remove_workspace,
            new_chat,
            actions: header_actions,
        } = harness_gtk::shell::shell_header(
            &state.borrow().workspaces,
            &state.borrow().workspace_id,
            None,
            Some("Vega — local models on Sirius OS"),
            32,
        );
        chat_title.set_hexpand(false);
        chat_title.set_xalign(0.0);
        chat_title.set_halign(gtk::Align::Start);
        header.add_css_class("vega-titlebar");
        sidebar_toggle.set_tooltip_text(Some("Toggle chat sidebar (F9)"));
        let mcp_button = gtk::Button::with_label("MCP");
        let tasks_button = gtk::Button::from_icon_name("appointment-new-symbolic");
        tasks_button.set_tooltip_text(Some("Tasks"));
        let files_button = gtk::Button::from_icon_name("folder-symbolic");
        files_button.set_tooltip_text(Some("Files"));
        let images_button = gtk::Button::from_icon_name("image-x-generic-symbolic");
        images_button.set_tooltip_text(Some("Images"));
        let memory_button = gtk::Button::with_label("Memory");
        let documents_button = gtk::Button::from_icon_name("x-office-document-symbolic");
        documents_button.set_tooltip_text(Some("Documents"));
        let sync_button = gtk::Button::with_label("Sync");
        let performance_button = gtk::Button::with_label("Performance");
        let compare_models_button = gtk::Button::with_label("Compare models");
        let help_button = gtk::Button::with_label("Help");
        let models_button = gtk::Button::from_icon_name("computer-symbolic");
        models_button.set_tooltip_text(Some("Models"));
        let settings_button = gtk::Button::from_icon_name("preferences-system-symbolic");
        settings_button.set_tooltip_text(Some("Settings"));
        let diagnostics_button = gtk::Button::with_label("Loop diagnostics");
        header_actions.append(&settings_button);
        header_actions.append(&models_button);
        header_actions.append(&tasks_button);
        header_actions.append(&files_button);
        header_actions.append(&images_button);
        header_actions.append(&documents_button);
        let more_popover = gtk::Popover::new();
        let more_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        more_box.set_margin_top(6);
        more_box.set_margin_bottom(6);
        more_box.set_margin_start(6);
        more_box.set_margin_end(6);
        more_box.set_size_request(180, -1);
        for button in [
            &help_button,
            &mcp_button,
            &memory_button,
            &sync_button,
            &performance_button,
            &compare_models_button,
        ] {
            button.add_css_class("flat");
            button.set_halign(gtk::Align::Fill);
            let popover = more_popover.clone();
            button.connect_clicked(move |_| popover.popdown());
            more_box.append(button);
        }
        more_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        diagnostics_button.add_css_class("flat");
        diagnostics_button.set_halign(gtk::Align::Fill);
        let popover = more_popover.clone();
        diagnostics_button.connect_clicked(move |_| popover.popdown());
        more_box.append(&diagnostics_button);
        more_popover.set_child(Some(&more_box));
        let more_button = gtk::MenuButton::new();
        more_button.set_icon_name("open-menu-symbolic");
        more_button.set_tooltip_text(Some("Main menu"));
        more_button.add_css_class("flat");
        more_button.set_valign(gtk::Align::Center);
        more_button.set_popover(Some(&more_popover));
        header_actions.append(&more_button);
        harness_gtk::overflow::install(&window, &header_actions, vec![
            settings_button.clone().upcast(), models_button.clone().upcast(),
            tasks_button.clone().upcast(), files_button.clone().upcast(),
            images_button.clone().upcast(), documents_button.clone().upcast(),
        ], 1050, None);
        {
            let performance_window = window.clone();
            performance_button.connect_clicked(move |_| {
                show_performance(&performance_window);
            });
            let compare_models_state = state.clone();
            let compare_models_window = window.clone();
            compare_models_button.connect_clicked(move |_| {
                show_model_compare(&compare_models_window, compare_models_state.clone());
            });
            let diagnostics_state = state.clone();
            let diagnostics_window = window.clone();
            let diagnostics_settings = settings_button.clone();
            diagnostics_button.connect_clicked(move |_| {
                show_loop_diagnostics(
                    &diagnostics_window,
                    diagnostics_state.clone(),
                    Some(diagnostics_settings.clone()),
                );
            });
        }
        {
            let documents_state = state.clone();
            let documents_window = window.clone();
            documents_button.connect_clicked(move |_| {
                show_documents(&documents_window, documents_state.clone());
            });
        }
        {
            let memory_state = state.clone();
            let memory_window = window.clone();
            memory_button.connect_clicked(move |_| {
                let (data, workspace) = {
                    let st = memory_state.borrow();
                    (st.data.clone(), st.workspace.clone())
                };
                let scope = workspace.to_string_lossy().to_string();
                let dialog = adw::Window::builder()
                    .title(format!("Memory — {}", workspace.display()))
                    .transient_for(&memory_window)
                    .default_width(650)
                    .default_height(520)
                    .build();
                let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
                content.set_margin_top(12); content.set_margin_bottom(12);
                content.set_margin_start(12); content.set_margin_end(12);
                let list = gtk::ListBox::new();
                list.set_selection_mode(gtk::SelectionMode::None);
                let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
                let status = gtk::Label::new(Some("Pinned entries are injected into every chat. Delete entries that are wrong or obsolete."));
                status.set_xalign(0.0);
                status.add_css_class("dim-label");
                content.append(&status);
                content.append(&scroll);
                let entries = harness_engine::memory::list(&data, &scope).unwrap_or_default();
                if entries.is_empty() {
                    let empty = gtk::Label::new(Some("No durable memory for this workspace yet."));
                    empty.set_margin_top(24);
                    list.append(&empty);
                }
                for entry in entries {
                    let row = gtk::ListBoxRow::new();
                    let body = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    body.set_margin_top(6); body.set_margin_bottom(6);
                    body.set_margin_start(8); body.set_margin_end(8);
                    let text = gtk::Label::new(Some(&format!("#{} [{}] {}", entry.id, entry.kind, entry.text)));
                    text.set_wrap(true);
                    text.set_xalign(0.0);
                    text.set_hexpand(true);
                    let pin = gtk::CheckButton::with_label("Pin");
                    pin.set_active(entry.pinned);
                    let pin_data = data.clone(); let pin_scope = scope.clone(); let pin_id = entry.id;
                    pin.connect_toggled(move |button| {
                        let _ = harness_engine::memory::set_pinned(&pin_data, pin_id, button.is_active());
                    });
                    let delete = gtk::Button::with_label("Delete");
                    delete.add_css_class("destructive-action");
                    let delete_data = data.clone(); let delete_scope = scope.clone(); let delete_id = entry.id;
                    let delete_row = row.clone(); let delete_list = list.clone();
                    delete.connect_clicked(move |_| {
                        let _ = harness_engine::memory::forget(&delete_data, delete_id);
                        delete_list.remove(&delete_row);
                    });
                    body.append(&text); body.append(&pin); body.append(&delete);
                    row.set_child(Some(&body));
                    list.append(&row);
                }
                dialog.set_content(Some(&content));
                attach_close_header(&dialog);
                dialog.present();
            });
        }


        let harness_gtk::shell::SidebarShell { sidebar, search, .. } = harness_gtk::shell::sidebar_shell();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let harness_gtk::shell::SessionActions {
            select_all,
            rename: rename_chat,
            pin: pin_chat,
            delete: delete_chat,
        } = harness_gtk::shell::session_actions();
        for button in [&select_all, &rename_chat, &pin_chat, &delete_chat] {
            actions.append(button);
        }
        sidebar.append(&actions);
        let export_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        export_row.set_margin_start(8);
        export_row.set_margin_end(8);
        export_row.set_margin_bottom(4);
        let export_format_combo = gtk::ComboBoxText::new();
        for (id, label) in [("md", "Markdown"), ("json", "JSON"), ("html", "HTML"), ("txt", "Text")] {
            export_format_combo.append(Some(id), label);
        }
        export_format_combo.set_active_id(Some("md"));
        export_format_combo.set_hexpand(true);
        let export_selected = gtk::Button::from_icon_name("document-send-symbolic");
        export_selected.add_css_class("flat");
        export_selected.set_tooltip_text(Some("Export selected chats"));
        export_row.append(&export_format_combo);
        export_row.append(&export_selected);
        sidebar.append(&export_row);
        let session_list = gtk::ListBox::new();
        session_list.add_css_class("navigation-sidebar");
        session_list.set_selection_mode(gtk::SelectionMode::Multiple);
        {
            let sync_state = state.clone();
            let sync_window = window.clone();
            let sync_session_list = session_list.clone();
            sync_button.connect_clicked(move |_| {
                show_sync(
                    &sync_window,
                    sync_state.clone(),
                    sync_session_list.clone(),
                );
            });
        }
        let session_scroll = gtk::ScrolledWindow::builder().child(&session_list).vexpand(true).build();
        sidebar.append(&session_scroll);
        let subagent_section = gtk::Box::new(gtk::Orientation::Vertical, 0);
        subagent_section.set_visible(false);
        let subagent_heading = gtk::Label::new(Some("Subagents"));
        subagent_heading.set_xalign(0.0);
        subagent_heading.set_margin_start(10);
        subagent_heading.set_margin_top(8);
        subagent_heading.add_css_class("heading");
        let subagent_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let subagent_scroll = gtk::ScrolledWindow::builder()
            .child(&subagent_list)
            .min_content_height(60)
            .max_content_height(220)
            .propagate_natural_height(true)
            .build();
        subagent_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        subagent_section.append(&subagent_heading);
        subagent_section.append(&subagent_scroll);
        sidebar.append(&subagent_section);

        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let workspace_tab_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        workspace_tab_row.add_css_class("vega-workspace-tab-row");
        let workspace_tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        workspace_tabs.add_css_class("vega-workspace-tabs");
        let add_tab = gtk::Button::from_icon_name("folder-new-symbolic");
        add_tab.add_css_class("flat");
        add_tab.set_tooltip_text(Some("Add a workspace folder"));
        let add_from_tab = add_workspace.clone();
        add_tab.connect_clicked(move |_| {
            add_from_tab.emit_clicked();
        });
        workspace_tab_row.append(&workspace_tabs);
        workspace_tab_row.append(&add_tab);
        main.append(&workspace_tab_row);
        refresh_workspace_tabs(&state, &workspace_tabs, &workspace_combo);
        let loop_banner = adw::Banner::new("Agent loop detected");
        loop_banner.set_title("Agent loop detected");
        loop_banner.set_button_label(Some("Diagnose"));
        loop_banner.set_revealed(false);
        main.append(&loop_banner);
        state.borrow_mut().loop_banner = Some(loop_banner.clone());
        let loop_banner_state = state.clone();
        let loop_banner_window = window.clone();
        let loop_banner_settings = settings_button.clone();
        loop_banner.connect_button_clicked(move |banner| {
            banner.set_revealed(false);
            show_loop_diagnostics(
                &loop_banner_window,
                loop_banner_state.clone(),
                Some(loop_banner_settings.clone()),
            );
        });
        main.set_widget_name("chat-area");
        let chat_view = ChatView::new_with_palette(shared_palette(state.borrow().theme));
        register_chat_view(&chat_view);
        chat_view.attach_path_handlers();
        chat_view.attach_path_style();
        chat_view.set_work_detail(state.borrow().work_detail);
        chat_view.set_show_tool_calls(state.borrow().show_tool_calls);
        let text = chat_view.text.clone();
        text.set_hexpand(true);
        text.set_top_margin(10);
        text.set_left_margin(12);
        text.set_right_margin(12);
        let text_scroll = gtk::ScrolledWindow::builder().child(&text).vexpand(true).hexpand(true).build();
        text_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Always);
        text_scroll.set_overlay_scrolling(false);
        text_scroll.set_margin_start(12);
        chat_view.attach_scroll(&text_scroll);
        let source_buffer = sourceview5::Buffer::new(None);
        let spell_checker = libspelling::Checker::default();
        if spell_checker.language().is_none() {
            let provider = libspelling::Provider::default();
            for code in ["en_US", "en_GB", "en"] {
                if provider.supports_language(code) { spell_checker.set_language(code); break; }
            }
        }
        let spell_available = spell_checker.language().is_some();
        let spell_adapter = libspelling::TextBufferAdapter::new(&source_buffer, &spell_checker);
        if let Some(tag) = spell_adapter.tag() {
            tag.set_underline(gtk::pango::Underline::Error);
            tag.set_underline_rgba(Some(&gtk::gdk::RGBA::new(0.93, 0.36, 0.36, 1.0)));
        }
        spell_adapter.set_enabled(spell_available);
        spell_adapter.invalidate_all();
        // libspelling defers bulk inserts, so pasted text stays unchecked until
        // something nudges the engine. Re-check the whole buffer after a paste.
        harness_gtk::spell::recheck_after_paste(&source_buffer, &spell_adapter);
        let entry = sourceview5::View::new();
        entry.set_buffer(Some(&source_buffer));
        entry.set_hexpand(true);
        entry.set_extra_menu(Some(&spell_adapter.menu_model()));
        entry.insert_action_group("spelling", Some(&spell_adapter));
        entry.set_wrap_mode(gtk::WrapMode::WordChar);
        entry.set_top_margin(8);
        entry.set_bottom_margin(8);
        entry.set_left_margin(8);
        entry.set_right_margin(8);
        entry.set_hexpand(true);
        entry.set_vexpand(true);
        entry.set_size_request(1, -1);
        entry.set_valign(gtk::Align::Fill);
        entry.set_tooltip_text(Some("Ask the local model…"));
        // The composer is resizable through the vertical handle below.
        let entry_scroll = gtk::ScrolledWindow::builder()
            .child(&entry)
            .min_content_height(72)
            .hexpand(true)
            .vexpand(true)
            .build();
        entry_scroll.set_size_request(1, -1);
        entry_scroll.set_min_content_width(0);
        entry_scroll.set_propagate_natural_width(false);
        entry_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        entry_scroll.set_valign(gtk::Align::Fill);
        entry_scroll.set_propagate_natural_height(false);
        let send = gtk::Button::from_icon_name("mail-send-symbolic");
        send.add_css_class("suggested-action");
        send.add_css_class("circular");
        send.set_tooltip_text(Some("Send"));
        let stop = gtk::Button::from_icon_name("media-playback-stop-symbolic");
        stop.add_css_class("flat");
        stop.set_tooltip_text(Some("Stop"));
        let emoji = gtk::MenuButton::new();
        emoji.set_icon_name("face-smile-symbolic");
        emoji.set_tooltip_text(Some("Insert emoji"));
        emoji.add_css_class("flat");
        let emoji_popover = gtk::Popover::new();
        let emoji_box = gtk::Grid::new();
        for (index, value) in ["😀", "😄", "😁", "😂", "🤣", "😊", "😍", "🤔", "👍", "👎", "👏", "🙏", "❤️", "🔥", "✅", "❌", "⚠️", "💡", "📌", "🚀", "🎉", "👀", "💬", "📎"].into_iter().enumerate() {
            let button = gtk::Button::with_label(value);
            button.add_css_class("flat");
            let buffer = source_buffer.clone();
            let popover = emoji_popover.clone();
            button.connect_clicked(move |_| {
                let mut iter = buffer.iter_at_mark(&buffer.get_insert());
                buffer.insert(&mut iter, value);
                popover.popdown();
            });
            emoji_box.attach(&button, (index % 8) as i32, (index / 8) as i32, 1, 1);
        }
        emoji_popover.set_child(Some(&emoji_box));
        emoji.set_popover(Some(&emoji_popover));
        let plan = gtk::ToggleButton::with_label("Plan");
        plan.set_tooltip_text(Some("Read-only planning mode: no edits or shell commands"));
        plan.set_valign(gtk::Align::Center);
        plan.set_size_request(-1, 34);
        let spell = gtk::ToggleButton::new();
        spell.set_icon_name("tools-check-spelling-symbolic");
        spell.set_tooltip_text(Some(if spell_available {
            "Toggle spell checking"
        } else {
            "No libspelling dictionary is available"
        }));
        spell.set_active(spell_available);
        if spell_available { spell.add_css_class("suggested-action"); }
        if !spell_available { spell.set_sensitive(false); }
        send.set_valign(gtk::Align::Center);
        stop.set_valign(gtk::Align::Center);
        spell.set_valign(gtk::Align::Center);
        send.set_size_request(-1, 34);
        stop.set_size_request(-1, 34);
        spell.set_size_request(-1, 34);
        let status = gtk::Label::new(Some(if model_pending { "starting the local model…" } else { "ready" }));
        status.set_xalign(0.0);
        status.set_margin_start(12);
        status.add_css_class("dim-label");
        {
            let compare_menu = gtk::Button::with_label("Compare selected chats");
            compare_menu.add_css_class("flat");
            compare_menu.set_halign(gtk::Align::Fill);
            compare_menu.set_tooltip_text(Some("Compare exactly two selected chats side by side"));
            more_box.append(&compare_menu);
            let compare_state = state.clone();
            let compare_window = window.clone();
            let compare_list = session_list.clone();
            let compare_status = status.clone();
            let compare_popover = more_popover.clone();
            compare_menu.connect_clicked(move |_| {
                compare_popover.popdown();
                let ids = selected_session_ids(&compare_state, &compare_list);
                if ids.len() != 2 {
                    compare_status.set_text("Select exactly two chats to compare.");
                    return;
                }
                show_session_compare(
                    &compare_window,
                    compare_state.clone(),
                    ids[0].clone(),
                    ids[1].clone(),
                );
                compare_status.set_text("");
            });
        }
        let undo = gtk::Button::with_label("Undo");
        undo.add_css_class("flat");
        undo.set_tooltip_text(Some("Restore tracked files to before the last turn"));
        undo.set_valign(gtk::Align::Center);
        undo.set_size_request(-1, 34);
        let undo_state = state.clone();
        let undo_status = status.clone();
        let undo_buffer = source_buffer.clone();
        undo.connect_clicked(move |_| {
            let (runtime, data, workspace, session) = {
                let st = undo_state.borrow();
                (st.runtime.clone(), st.data.clone(), st.workspace.clone(), st.session.clone())
            };
            let Some(session) = session else {
                undo_status.set_text("undo: no active session");
                return;
            };
            match runtime.block_on(harness_engine::snapshot::restore_last(&workspace, &data, &session)) {
                Ok(message) => {
                    let rewind = runtime.block_on(async {
                        let session = harness_engine::session::Session::open(&data, &session).await?;
                        session.rewind_last_turn().await
                    });
                    match rewind {
                        Ok(prompt) => {
                            undo_buffer.set_text(&prompt);
                            undo_status.set_text(&format!("undo: {message}; last turn removed"));
                        }
                        Err(error) => undo_status.set_text(&format!("undo: {message}; conversation rewind failed: {error:#}")),
                    }
                }
                Err(error) => undo_status.set_text(&format!("undo failed: {error:#}")),
            }
        });
        let copy_chat = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy_chat.add_css_class("flat");
        copy_chat.set_tooltip_text(Some("Copy chat"));
        let text_copy = text.clone();
        copy_chat.connect_clicked(move |_| {
            let buffer = text_copy.buffer();
            let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
            if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&content); }
        });
        let attach_text = gtk::Button::from_icon_name("mail-attachment-symbolic");
        attach_text.add_css_class("flat");
        attach_text.set_tooltip_text(Some("Attach text files to the next message"));
        let attach_image = gtk::Button::from_icon_name("image-x-generic-symbolic");
        attach_image.add_css_class("flat");
        attach_image.set_tooltip_text(Some("Attach images to the next message"));
        let clear_attachments = gtk::Button::from_icon_name("edit-clear-all-symbolic");
        clear_attachments.add_css_class("flat");
        clear_attachments.set_tooltip_text(Some("Remove staged attachments"));
        let attachment_label = gtk::Label::new(None);
        attachment_label.set_xalign(0.0);
        attachment_label.set_hexpand(true);
        attachment_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        attachment_label.add_css_class("dim-label");
        let attachment_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        attachment_bar.set_margin_start(12);
        attachment_bar.set_margin_end(12);
        attachment_bar.append(&attach_text);
        attachment_bar.append(&attach_image);
        attachment_bar.append(&clear_attachments);
        attachment_bar.append(&attachment_label);

        let state_attach_text = state.clone();
        let label_attach_text = attachment_label.clone();
        let status_attach_text = status.clone();
        let window_attach_text = window.clone();
        attach_text.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::builder()
                .title("Attach text files")
                .transient_for(&window_attach_text)
                .action(gtk::FileChooserAction::Open)
                .build();
            chooser.set_select_multiple(true);
            let state_pick = state_attach_text.clone();
            let label_pick = label_attach_text.clone();
            let status_pick = status_attach_text.clone();
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    let files = chooser.files();
                    for index in 0..files.n_items() {
                        let Some(file) = files.item(index).and_then(|item| item.downcast::<gtk::gio::File>().ok()) else { continue; };
                        let Some(path) = file.path() else { continue; };
                        let Ok(metadata) = std::fs::metadata(&path) else { continue; };
                        if metadata.len() > 200_000 {
                            status_pick.set_text("Text attachment is too large (200 KB limit).");
                            continue;
                        }
                        let Ok(content) = std::fs::read_to_string(&path) else { continue; };
                        let name = path.file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                        let mut st = state_pick.borrow_mut();
                        if st.attachments.len() >= 4 {
                            status_pick.set_text("At most four text attachments per message.");
                            break;
                        }
                        st.attachments.push((name, content));
                    }
                    label_pick.set_text(&attachments_summary(&state_pick));
                }
                chooser.destroy();
            });
            chooser.show();
        });

        let state_attach_image = state.clone();
        let label_attach_image = attachment_label.clone();
        let status_attach_image = status.clone();
        let window_attach_image = window.clone();
        attach_image.connect_clicked(move |_| {
            if selected_model_projector().is_none() {
                status_attach_image.set_text("No vision projector is selected; image attachments may fail.");
            }
            let chooser = gtk::FileChooserNative::builder()
                .title("Attach images")
                .transient_for(&window_attach_image)
                .action(gtk::FileChooserAction::Open)
                .build();
            chooser.set_select_multiple(true);
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Images"));
            filter.add_mime_type("image/*");
            chooser.add_filter(&filter);
            let state_pick = state_attach_image.clone();
            let label_pick = label_attach_image.clone();
            let status_pick = status_attach_image.clone();
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    let files = chooser.files();
                    for index in 0..files.n_items() {
                        let Some(file) = files.item(index).and_then(|item| item.downcast::<gtk::gio::File>().ok()) else { continue; };
                        let Some(path) = file.path() else { continue; };
                        let Ok(metadata) = std::fs::metadata(&path) else { continue; };
                        if metadata.len() > 8 * 1024 * 1024 {
                            status_pick.set_text("Image attachment is too large (8 MB limit).");
                            continue;
                        }
                        let Ok(bytes) = std::fs::read(&path) else { continue; };
                        let name = path.file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
                        let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("png");
                        let mime = match ext.to_ascii_lowercase().as_str() {
                            "jpg" | "jpeg" => "image/jpeg",
                            "webp" => "image/webp",
                            "gif" => "image/gif",
                            "svg" => "image/svg+xml",
                            _ => "image/png",
                        };
                        let data = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
                        let mut st = state_pick.borrow_mut();
                        if st.images.len() >= 4 {
                            status_pick.set_text("At most four image attachments per message.");
                            break;
                        }
                        st.images.push((name, data));
                    }
                    label_pick.set_text(&attachments_summary(&state_pick));
                }
                chooser.destroy();
            });
            chooser.show();
        });

        let state_clear_attachments = state.clone();
        let label_clear_attachments = attachment_label.clone();
        let status_clear_attachments = status.clone();
        clear_attachments.connect_clicked(move |_| {
            let mut st = state_clear_attachments.borrow_mut();
            st.attachments.clear();
            st.images.clear();
            drop(st);
            label_clear_attachments.set_text("");
            status_clear_attachments.set_text("attachments cleared");
        });
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_margin_start(12);
        actions.set_margin_end(12);
        actions.set_margin_bottom(6);
        actions.set_halign(gtk::Align::End);
        let library = gtk::Button::with_label("Library");
        library.add_css_class("flat");
        library.set_tooltip_text(Some("Prompt templates and workflow presets"));
        let library_state = state.clone();
        let library_buffer = source_buffer.clone();
        let library_plan = plan.clone();
        let library_window = window.clone();
        library.connect_clicked(move |_| {
            show_library(
                &library_window,
                library_state.clone(),
                library_buffer.clone(),
                library_plan.clone(),
            );
        });
        let composer_popover = gtk::Popover::new();
        let composer_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        composer_box.set_margin_top(6);
        composer_box.set_margin_bottom(6);
        composer_box.set_margin_start(6);
        composer_box.set_margin_end(6);
        composer_box.set_size_request(200, -1);
        let templates_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        populate_prompt_templates_box(&templates_box, &source_buffer, &composer_popover);
        let refresh_templates_box = templates_box.clone();
        let refresh_templates_buffer = source_buffer.clone();
        let refresh_templates_popover = composer_popover.clone();
        composer_popover.connect_map(move |_| {
            populate_prompt_templates_box(
                &refresh_templates_box,
                &refresh_templates_buffer,
                &refresh_templates_popover,
            );
        });
        composer_box.append(&templates_box);
        composer_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        for button in [&library, &undo] {
            button.add_css_class("flat");
            button.set_halign(gtk::Align::Start);
            let popover = composer_popover.clone();
            button.connect_clicked(move |_| popover.popdown());
        }
        plan.add_css_class("flat");
        plan.set_halign(gtk::Align::Start);
        plan.set_size_request(-1, -1);
        let popover = composer_popover.clone();
        plan.connect_clicked(move |_| popover.popdown());
        composer_box.append(&library);
        composer_box.append(&plan);
        composer_box.append(&undo);
        composer_popover.set_child(Some(&composer_box));
        let composer_more = gtk::MenuButton::new();
        composer_more.set_icon_name("view-more-symbolic");
        composer_more.set_tooltip_text(Some("Composer actions"));
        composer_more.add_css_class("flat");
        composer_more.set_valign(gtk::Align::Center);
        composer_more.set_popover(Some(&composer_popover));
        actions.append(&send); actions.append(&stop); actions.append(&emoji); actions.append(&spell); actions.append(&copy_chat);
        attachment_bar.append(&composer_more);
        {
            let row = actions.clone();
            window.add_tick_callback(move |window, _clock| {
                row.set_halign(if window.width() < 1050 { gtk::Align::Start } else { gtk::Align::End });
                gtk::glib::ControlFlow::Continue
            });
        }
        let input_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        input_row.set_margin_top(6);
        input_row.set_margin_bottom(10);
        input_row.set_margin_start(12);
        input_row.set_margin_end(12);
        input_row.set_vexpand(false);
        input_row.append(&entry_scroll);
        let composer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        composer.set_vexpand(true);
        composer.append(&attachment_bar);
        composer.append(&actions);
        composer.append(&input_row);
        let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bottom.set_vexpand(true);
        bottom.append(&status); bottom.append(&composer);
        let chat_pane = gtk::Paned::new(gtk::Orientation::Vertical);
        chat_pane.set_start_child(Some(&text_scroll));
        chat_pane.set_end_child(Some(&bottom));
        chat_pane.set_resize_start_child(true);
        chat_pane.set_resize_end_child(false);
        chat_pane.set_shrink_start_child(false);
        chat_pane.set_shrink_end_child(false);
        chat_pane.set_wide_handle(true);
        let state_pane = state.clone();
        let state_pane_height = state_pane.clone();
        let state_pane_map = state_pane.clone();
        chat_pane.connect_map(move |pane| {
            let height = pane.height();
            if height <= 100 { return; }
            let desired = state_pane_map.borrow().composer_height.clamp(96, (height - 160).max(96));
            pane.set_position((height - desired).max(120));
        });
        // Persist the prompt height, not a fixed position from the top, so a
        // window resize does not make the transcript dominate.
        chat_pane.connect_notify_local(Some("height"), move |pane, _| {
            let height = pane.height();
            if height <= 100 { return; }
            let desired = state_pane_height.borrow().composer_height.clamp(120, (height - 160).max(120));
            let position = (height - desired).max(120);
            if pane.position() != position {
                pane.set_position(position);
            }
        });
        chat_pane.connect_position_notify(move |pane| {
            if pane.height() <= 100 || pane.position() <= 0 { return; }
            let height = (pane.height() - pane.position()).max(120);
            let changed = {
                let mut st = state_pane.borrow_mut();
                if st.composer_height == height { false } else { st.composer_height = height; true }
            };
            if changed { save_work_settings(&state_pane); }
        });
        main.append(&chat_pane);

        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&sidebar));
        split.set_end_child(Some(&main));
        split.set_position(270);
        split.set_wide_handle(true);
        split.set_resize_start_child(true);
        split.set_shrink_start_child(false);
        harness_gtk::shell::connect_sidebar_toggle(&sidebar, &sidebar_toggle, None);
        let key = gtk::EventControllerKey::new();
        let toggle_key = sidebar_toggle.clone();
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gtk::gdk::Key::F9 { toggle_key.set_active(!toggle_key.is_active()); gtk::glib::Propagation::Stop } else { gtk::glib::Propagation::Proceed }
        });
        window.add_controller(key);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&split));
        window.set_content(Some(&toolbar));
        refresh_sessions(&state, &session_list);

        let chat_context = gtk::GestureClick::new();
        chat_context.set_button(3);
        let state_context_chat = state.clone();
        let list_context_chat = session_list.clone();
        let window_context_chat = window.clone();
        chat_context.connect_pressed(move |_, _, _, y| {
            let Some(row) = list_context_chat.row_at_y(y as i32) else { return; };
            let id = row.widget_name().to_string();
            list_context_chat.select_row(Some(&row));
            let popover = gtk::Popover::new();
            popover.set_parent(&row);
            popover.set_has_arrow(false);
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let rename = gtk::Button::with_label("Rename");
            let pin = gtk::Button::with_label("Pin / unpin");
            let delete = gtk::Button::with_label("Delete");
            for button in [&rename, &pin, &delete] { button.add_css_class("flat"); button.set_halign(gtk::Align::Start); menu.append(button); }
            for (label, format) in [("Export Markdown", "md"), ("Export JSON", "json"), ("Export HTML", "html"), ("Export text", "txt")] {
                let button = gtk::Button::with_label(label);
                button.add_css_class("flat");
                button.set_halign(gtk::Align::Start);
                menu.append(&button);
                let state_export = state_context_chat.clone();
                let window_export = window_context_chat.clone();
                let id_export = id.clone();
                let pop_export = popover.clone();
                button.connect_clicked(move |_| {
                    pop_export.popdown();
                    let (runtime, data) = { let st = state_export.borrow(); (st.runtime.clone(), st.data.clone()) };
                    export_session(&window_export, &runtime, &data, &id_export, format);
                });
            }
            popover.set_child(Some(&menu));

            let state_rename = state_context_chat.clone(); let list_rename = list_context_chat.clone(); let window_rename = window_context_chat.clone(); let id_rename = id.clone(); let pop_rename = popover.clone();
            rename.connect_clicked(move |_| {
                pop_rename.popdown();
                let initial = state_rename.borrow().sessions.iter().find(|item| item.id == id_rename).map(|item| item.title.clone()).unwrap_or_default();
                let state_prompt = state_rename.clone(); let list_prompt = list_rename.clone(); let id_prompt = id_rename.clone();
                prompt_name(&window_rename, "Rename chat", &initial, move |name| { update_session_meta(&state_prompt, &id_prompt, Some(name), None); refresh_sessions(&state_prompt, &list_prompt); });
            });
            let state_pin = state_context_chat.clone(); let list_pin = list_context_chat.clone(); let id_pin = id.clone(); let pop_pin = popover.clone();
            pin.connect_clicked(move |_| {
                pop_pin.popdown();
                let target = state_pin.borrow().sessions.iter().find(|item| item.id == id_pin).map(|item| !item.pinned).unwrap_or(true);
                update_session_meta(&state_pin, &id_pin, None, Some(target));
                refresh_sessions(&state_pin, &list_pin);
            });
            let state_delete = state_context_chat.clone(); let list_delete = list_context_chat.clone(); let id_delete = id.clone(); let pop_delete = popover.clone();
            delete.connect_clicked(move |_| { pop_delete.popdown(); delete_session_file(&state_delete, &id_delete); refresh_sessions(&state_delete, &list_delete); });
            popover.popup();
        });
        session_list.add_controller(chat_context);

        let state_search = state.clone(); let list_search = session_list.clone();
        search.connect_search_changed(move |entry| {
            {
                let mut st = state_search.borrow_mut();
                st.search = entry.text().to_string();
                st.search_hits.clear();
                st.search_key.clear();
                st.search_pending_key.clear();
                st.searching = false;
                st.search_generation = st.search_generation.wrapping_add(1);
            }
            refresh_sessions(&state_search, &list_search);
        });
        let list_select = session_list.clone();
        let state_select = state.clone();
        select_all.connect_clicked(move |_| {
            let all: Vec<String> = state_select.borrow().sessions.iter().map(|session| session.id.clone()).collect();
            let should_select = state_select.borrow().selected.len() != all.len();
            {
                let mut st = state_select.borrow_mut();
                st.selected.clear();
                if should_select { st.selected.extend(all); }
            }
            refresh_sessions(&state_select, &list_select);
        });
        let state_rename = state.clone(); let list_rename = session_list.clone(); let window_rename = window.clone();
        rename_chat.connect_clicked(move |_| {
            let Some(id) = selected_session_ids(&state_rename, &list_rename).into_iter().next() else { return; };
            let initial = state_rename.borrow().sessions.iter().find(|item| item.id == id).map(|item| item.title.clone()).unwrap_or_default();
            let state_prompt = state_rename.clone(); let list_prompt = list_rename.clone();
            prompt_name(&window_rename, "Rename chat", &initial, move |name| {
                update_session_meta(&state_prompt, &id, Some(name), None);
                refresh_sessions(&state_prompt, &list_prompt);
            });
        });
        let state_pin = state.clone(); let list_pin = session_list.clone();
        pin_chat.connect_clicked(move |_| {
            let ids = selected_session_ids(&state_pin, &list_pin);
            if ids.is_empty() { return; }
            let target = state_pin.borrow().sessions.iter().find(|item| item.id == ids[0]).map(|item| !item.pinned).unwrap_or(true);
            for id in ids { update_session_meta(&state_pin, &id, None, Some(target)); }
            refresh_sessions(&state_pin, &list_pin);
        });
        let state_delete = state.clone(); let list_delete_chat = session_list.clone();
        delete_chat.connect_clicked(move |_| {
            let ids = selected_session_ids(&state_delete, &list_delete_chat);
            for id in ids { delete_session_file(&state_delete, &id); }
            refresh_sessions(&state_delete, &list_delete_chat);
        });
        let state_export = state.clone();
        let list_export = session_list.clone();
        let window_export = window.clone();
        let status_export = status.clone();
        let format_export = export_format_combo.clone();
        export_selected.connect_clicked(move |_| {
            let mut ids = selected_session_ids(&state_export, &list_export);
            ids.sort();
            if ids.is_empty() {
                status_export.set_text("select one or more chats first");
                return;
            }
            let format = format_export.active_id().unwrap_or_else(|| "md".into()).to_string();
            let chooser = gtk::FileChooserNative::builder()
                .title("Export selected chats")
                .transient_for(&window_export)
                .action(gtk::FileChooserAction::SelectFolder)
                .build();
            let state_write = state_export.clone();
            let status_write = status_export.clone();
            let format_write = format;
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    if let Some(dir) = chooser.file().and_then(|file| file.path()) {
                        let (runtime, data) = {
                            let st = state_write.borrow();
                            (st.runtime.clone(), st.data.clone())
                        };
                        let mut written = 0;
                        for (index, id) in ids.iter().enumerate() {
                            if let Some((title, text)) = format_session(&runtime, &data, id, &format_write) {
                                let stem = title.replace(['/', '\\'], "-");
                                let path = dir.join(format!("{stem}-{index}.{format_write}"));
                                if std::fs::write(path, text).is_ok() { written += 1; }
                            }
                        }
                        status_write.set_text(&format!("exported {written}/{} chats", ids.len()));
                    }
                }
                chooser.destroy();
            });
            chooser.show();
        });

        let state_ws = state.clone();
        let list_ws = session_list.clone();
        let remove_ws_button = remove_workspace.clone();
        let tabs_ws = workspace_tabs.clone();
        workspace_combo.connect_changed(move |combo| {
            let Some(id) = combo.active_id() else { return; };
            let mut st = state_ws.borrow_mut();
            if let Some((new_id, new_path)) = st.workspaces.iter().find(|item| item.id == id).map(|item| (item.id.clone(), item.path.clone())) {
                st.workspace_id = new_id;
                st.workspace = PathBuf::from(new_path);
                st.session = None;
                let current_id = st.workspace_id.clone();
                if !st.open_workspaces.iter().any(|item| item == &current_id) {
                    st.open_workspaces.push(current_id);
                }
            }
            let can_remove = st.workspaces.iter().any(|item| item.id == st.workspace_id && !item.builtin);
            drop(st);
            remove_ws_button.set_sensitive(can_remove);
            let (runtime, data) = { let st = state_ws.borrow(); (st.runtime.clone(), st.data.clone()) };
            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                state_ws.borrow_mut().sessions = sessions;
            }
            refresh_sessions(&state_ws, &list_ws);
            save_work_settings(&state_ws);
            refresh_workspace_tabs(&state_ws, &tabs_ws, combo);
        });

        let state_add_ws = state.clone();
        let combo_add_ws = workspace_combo.clone();
        let list_add_ws = session_list.clone();
        let window_add_ws = window.clone();
        let status_add_ws = status.clone();
        add_workspace.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::builder()
                .title("Add workspace folder")
                .transient_for(&window_add_ws)
                .action(gtk::FileChooserAction::SelectFolder)
                .build();
            let state_choose = state_add_ws.clone();
            let combo_choose = combo_add_ws.clone();
            let list_choose = list_add_ws.clone();
            let status_choose = status_add_ws.clone();
            let parent = window_add_ws.clone();
            chooser.connect_response(move |chooser, response| {
                if response != gtk::ResponseType::Accept { return; }
                let Some(path) = chooser.file().and_then(|file| file.path()) else { return; };
                let existing = state_choose.borrow().workspaces.iter()
                    .find(|item| Path::new(&item.path) == path).cloned();
                if let Some(workspace) = existing {
                    let mut st = state_choose.borrow_mut();
                    st.workspace_id = workspace.id.clone();
                    st.workspace = PathBuf::from(&workspace.path);
                    st.session = None;
                    drop(st);
                    combo_choose.set_active_id(Some(&workspace.id));
                    status_choose.set_text(&format!("workspace: {}", workspace.path));
                    refresh_sessions(&state_choose, &list_choose);
                    save_work_settings(&state_choose);
                    return;
                }
                let default = path.file_name().and_then(|name| name.to_str()).unwrap_or("workspace").to_string();
                let path_text = path.to_string_lossy().to_string();
                let state_prompt = state_choose.clone();
                let combo_prompt = combo_choose.clone();
                let list_prompt = list_choose.clone();
                let status_prompt = status_choose.clone();
                prompt_name(&parent, "Workspace name", &default, move |name| {
                    if name.trim().is_empty() { return; }
                    let (runtime, data, base) = { let st = state_prompt.borrow(); (st.runtime.clone(), st.data.clone(), st.base.clone()) };
                    match runtime.block_on(workspaces::create(&data, &base, &name, &path_text)) {
                        Ok(workspace) => {
                            let mut st = state_prompt.borrow_mut();
                            st.workspaces.push(workspace.clone());
                            st.workspace_id = workspace.id.clone();
                            st.workspace = PathBuf::from(&workspace.path);
                            st.session = None;
                            drop(st);
                            combo_prompt.append(Some(&workspace.id), &workspace.name);
                            combo_prompt.set_active_id(Some(&workspace.id));
                            status_prompt.set_text(&format!("workspace: {}", workspace.path));
                            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                                state_prompt.borrow_mut().sessions = sessions;
                            }
                            refresh_sessions(&state_prompt, &list_prompt);
                            save_work_settings(&state_prompt);
                        }
                        Err(error) => status_prompt.set_text(&format!("workspace failed: {error}")),
                    }
                });
            });
            chooser.show();
        });

        let state_remove = state.clone();
        let window_remove = window.clone();
        let combo_remove = workspace_combo.clone();
        let status_remove = status.clone();
        let button_remove = remove_workspace.clone();
        let list_remove = session_list.clone();
        let tabs_remove = workspace_tabs.clone();
        remove_workspace.connect_clicked(move |_| {
            let (workspace, runtime, data) = {
                let st = state_remove.borrow();
                let workspace = st.workspaces.iter()
                    .find(|item| item.id == st.workspace_id && !item.builtin)
                    .cloned();
                (workspace, st.runtime.clone(), st.data.clone())
            };
            let Some(workspace) = workspace else {
                status_remove.set_text("select a removable workspace first");
                return;
            };
            let dialog = adw::MessageDialog::new(
                Some(&window_remove),
                Some("Remove workspace?"),
                Some(&format!("Remove \"{}\" from the workspace list? The folder and its files are not deleted.", workspace.name)),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("remove", "Remove");
            dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            let state_response = state_remove.clone();
            let combo_response = combo_remove.clone();
            let status_response = status_remove.clone();
            let button_response = button_remove.clone();
            let list_response = list_remove.clone();
            let tabs_response = tabs_remove.clone();
            let ws_id = workspace.id.clone();
            let ws_name = workspace.name.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "remove" { return; }
                let (runtime, data) = { let st = state_response.borrow(); (st.runtime.clone(), st.data.clone()) };
                match runtime.block_on(workspaces::delete(&data, &ws_id)) {
                    Ok(true) => {
                        let (new_id, can_remove) = {
                            let mut st = state_response.borrow_mut();
                            st.workspaces.retain(|item| item.id != ws_id);
                            if st.workspace_id == ws_id {
                                if let Some(home_ws) = st.workspaces.iter().find(|item| item.builtin).cloned() {
                                    st.workspace_id = home_ws.id;
                                    st.workspace = PathBuf::from(home_ws.path);
                                } else {
                                    st.workspace_id = "home".to_string();
                                    st.workspace = st.base.clone();
                                }
                                st.session = None;
                            }
                            st.open_workspaces.retain(|item| item != &ws_id);
                            let current_id = st.workspace_id.clone();
                            if !st.open_workspaces.iter().any(|item| item == &current_id) {
                                st.open_workspaces.push(current_id);
                            }
                            let can_remove = st.workspaces.iter().any(|item| item.id == st.workspace_id && !item.builtin);
                            (st.workspace_id.clone(), can_remove)
                        };
                        // GtkComboBoxText removes by row index, not id.
                        combo_response.set_active_id(Some(&ws_id));
                        if let Some(index) = combo_response.active() {
                            combo_response.remove(index as i32);
                        }
                        combo_response.set_active_id(Some(&new_id));
                        button_response.set_sensitive(can_remove);
                        if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                            state_response.borrow_mut().sessions = sessions;
                        }
                        refresh_sessions(&state_response, &list_response);
                        save_work_settings(&state_response);
                        refresh_workspace_tabs(&state_response, &tabs_response, &combo_response);
                        status_response.set_text(&format!("removed workspace: {ws_name}"));
                    }
                    Ok(false) => status_response.set_text("workspace not found"),
                    Err(error) => status_response.set_text(&format!("remove failed: {error}")),
                }
            });
            dialog.present();
        });

        let state_open = state.clone();
        let text_open = text.clone();
        let combo_open = workspace_combo.clone();
        let title_open = chat_title.clone();
        let scroll_open = text_scroll.clone();
        let list_open = session_list.clone();
        let window_open = window.clone();
        let status_open = status.clone();
        let chat_view_open = chat_view.clone();
        session_list.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            let (runtime, data, title, target_workspace) = {
                let mut st = state_open.borrow_mut();
                let found = st.sessions.iter().find(|item| item.id == id).cloned();
                let target_id = found.as_ref().and_then(|found| {
                    if found.workspace.is_empty() {
                        st.workspaces.iter().find(|item| item.builtin).map(|item| item.id.clone())
                    } else {
                        Some(found.workspace.clone())
                    }
                });
                let target = target_id.and_then(|id| st.workspaces.iter().find(|item| item.id == id).cloned());
                let target_id = target.as_ref().map(|item| item.id.clone());
                if let Some(workspace) = &target {
                    st.workspace_id = workspace.id.clone();
                    st.workspace = PathBuf::from(&workspace.path);
                }
                (st.runtime.clone(), st.data.clone(), found.map(|item| item.title).unwrap_or_else(|| "Chat".into()), target_id)
            };
            if let Some(target) = &target_workspace {
                if combo_open.active_id().as_deref() != Some(target.as_str()) {
                    combo_open.set_active_id(Some(target));
                }
            }
            title_open.set_text(&title);
            if let Ok(session) = runtime.block_on(Session::open(&data, &id)) {
                if let Ok(history) = runtime.block_on(session.load_messages()) {
                    chat_view_open.clear();
                    let mut action_after = vec![false; history.len()];
                    let mut last_assistant = None;
                    for (index, message) in history.iter().enumerate() {
                        if message.role == "user" {
                            if let Some(previous) = last_assistant.take() { action_after[previous] = true; }
                        } else if message.role == "assistant" {
                            last_assistant = Some(index);
                        }
                    }
                    if let Some(previous) = last_assistant { action_after[previous] = true; }
                    let mut last_role = "";
                    for (message_index, message) in history.into_iter().enumerate() {
                        if message.role == "system" { continue; }
                        let content = message.content.unwrap_or_default();
                        if message.role == "tool" {
                            chat_view_open.add_tool_output("Tool output", &content);
                            continue;
                        }
                        let role = if message.role == "assistant" { "Agent" } else if message.role == "user" { "You" } else { continue };
                        if role != last_role { chat_view_open.append_role(role); last_role = role; }
                        if role == "Agent" {
                            chat_view_open.append_markdown(&format!("{content}\n"));
                            if action_after[message_index] {
                                add_message_actions(&chat_view_open, &window_open, &id, message_index, &content, &state_open, &list_open, &status_open);
                            }
                        } else {
                            chat_view_open.append_user(&format!("{content}\n"));
                        }
                    }
                }
                save_last_session(&data, &id);
                state_open.borrow_mut().session = Some(id);
            }
            scroll_open.hadjustment().set_value(0.0);
            // The transcript was just rebuilt; wait for the layout to settle
            // before pinning to the bottom, otherwise the restored chat opens
            // part-way up.
            chat_view_open.scroll_to_bottom_settled();
            list_open.unselect_all();
        });

        let state_send = state.clone();
        let text_send = text.clone();
        let title_send = chat_title.clone();
        let scroll_send = text_scroll.clone();
        let status_send = status.clone();
        let entry_send = entry.clone();
        let attachment_send = attachment_label.clone();

        let session_list_send = session_list.clone();
        let chat_view_send = chat_view.clone();
        send.connect_clicked(move |_| {
            let prompt = input_text(&entry_send);
            if prompt.trim().is_empty() { return; }
            let mut st = state_send.borrow_mut();
            if st.busy { return; }
            if st.memory_profile_switching {
                status_send.set_text("Switching memory profile; try again when the model is ready");
                return;
            }
            if let Some(banner) = st.loop_banner.as_ref() {
                banner.set_revealed(false);
            }
            let selected_profile = st.remote_enabled && !st.remote.profile.trim().is_empty();
            let remote_profile = selected_profile.then(|| {
                st.profiles.iter()
                    .find(|entry| entry.name == st.remote.profile)
                    .map(|entry| entry.profile.clone())
            }).flatten();
            if selected_profile && remote_profile.is_none() {
                status_send.set_text("selected remote profile was not found; choose another profile");
                return;
            }
            let profile_spec = remote_profile.as_ref().map(profile_provider);
            let remote_spec = if profile_spec.is_some() {
                profile_spec
            } else {
                st.remote_enabled.then(|| remote_provider_spec(&st.remote))
            };
            let remote_endpoint = if let Some(profile) = &remote_profile {
                profile.endpoint.clone().or_else(|| profile_spec.map(|spec| spec.endpoint.to_string())).unwrap_or_default()
            } else {
                remote_spec
                    .map(|spec| {
                        if st.remote.endpoint.trim().is_empty() {
                            spec.endpoint.to_string()
                        } else {
                            st.remote.endpoint.clone()
                        }
                    })
                    .unwrap_or_default()
            };
            let remote_model = if let Some(profile) = &remote_profile {
                profile.model.clone()
            } else {
                remote_spec
                    .map(|spec| {
                        if st.remote.model.trim().is_empty() {
                            spec.model.to_string()
                        } else {
                            st.remote.model.clone()
                        }
                    })
                    .unwrap_or_default()
            };
            let remote_api_key = if let Some(profile) = &remote_profile {
                profile_key(profile)
            } else {
                remote_spec.and_then(|spec| {
                    let explicit = (st.remote.provider == "custom").then_some("CUSTOM_API_KEY");
                    harness_engine::providers::api_key_with(&spec, explicit).ok().flatten()
                })
            };
            if remote_spec.is_some() {
                if remote_endpoint.trim().is_empty() || remote_model.trim().is_empty() {
                    status_send.set_text("remote provider endpoint/model is not configured");
                    return;
                }
                let needs_key = remote_spec.is_some_and(|spec| spec.key_env.is_some());
                if needs_key && remote_api_key.is_none() {
                    status_send.set_text("missing API key for the remote provider");
                    return;
                }
            }
            if remote_spec.is_none() && st.model.trim().is_empty() {
                status_send.set_text("model not detected; start the local model server");
                return;
            }
            if remote_spec.is_none() && st.model_pending {
                status_send.set_text("starting the local model…");
                return;
            }
            let mut request = prompt.clone();
            for (name, content) in &st.attachments {
                request.push_str(&format!("\n\nAttached file: {name}\n```\n{content}\n```"));
            }
            let images: Vec<String> = st.images.iter().map(|(_, data)| data.clone()).collect();
            st.attachments.clear();
            st.images.clear();
            attachment_send.set_text("");
            input_clear(&entry_send);
            if title_send.text() == "New chat" { title_send.set_text(&prompt.chars().take(60).collect::<String>()); }
            st.busy = true;
            status_send.set_text("thinking…");
            // Sending is an explicit request to see the answer, so resume
            // following even if the user had scrolled up to read history.
            chat_view_send.resume_following();
            chat_view_send.append_role("You");
            chat_view_send.append_user(&format!("{request}\n"));
            chat_view_send.append_role("Agent");
            let response_mark = chat_view_send.begin_assistant();
            st.response_start = Some(response_mark);
            st.response_text.clear();
            scroll_send.hadjustment().set_value(0.0);
            let endpoint = if remote_spec.is_some() { remote_endpoint.clone() } else { st.endpoint.clone() };
            let model = if remote_spec.is_some() { remote_model.clone() } else { st.model.clone() };
            let workspace = st.workspace.clone(); let data = st.data.clone();
            let workspace_id = st.workspace_id.clone();
            let workspace_meta = st.workspaces.iter().find(|item| item.id == workspace_id).cloned();
            let session_id = st.session.clone();
            let mcp_servers = st.mcp_servers.clone();
            let plugins = st.plugins.clone();
            let disabled_skills: Vec<String> = st.disabled_skills.iter().cloned().collect();
            let disabled_plugins: Vec<String> = st.disabled_plugins.iter().cloned().collect();
            let orchestrator = st.orchestrator;
            let teamwork = st.teamwork;
            let web_research = st.web_research;
            let documents_enabled = st.documents;
            let plan_mode = st.plan_mode;
            let permission_mode = st.permission_mode.clone();
            let configured_tool_profile = st.tool_profile.clone();
            let reasoning_effort = (st.reasoning_effort != "off")
                .then(|| st.reasoning_effort.clone());
            let cancel = Arc::new(AtomicBool::new(false));
            st.cancel = Some(cancel.clone());
            let approval_auto = Arc::new(AtomicBool::new(false));
            st.approval_session = false;
            st.approval_auto = Some(approval_auto.clone());
            let (tx, rx) = unbounded_channel(); st.tx = tx.clone(); st.rx = Some(rx);
            let rt = st.runtime.clone();
            let handle = rt.spawn(async move {
                let (session, history) = match session_id {
                    Some(id) => match Session::open(&data, &id).await {
                        Ok(session) => match session.load_for_model().await { Ok(history) => (session, history), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    },
                    None => match Session::create(&data, &model).await {
                        Ok(session) => {
                            if let Some(ws) = &workspace_meta {
                                let _ = session.append(serde_json::json!({
                                    "type": "workspace",
                                    "id": ws.id,
                                    "name": ws.name,
                                    "path": ws.path,
                                })).await;
                            }
                            (session, Vec::new())
                        }
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    },
                };
                save_last_session(&data, &session.id);
                let mut subagent_events = harness_engine::orchestrator::AsyncRegistry::global().subscribe();
                let subagent_tx = tx.clone();
                let subagent_session = session.id.clone();
                let subagent_forward = tokio::spawn(async move {
                    while let Ok(task) = subagent_events.recv().await {
                        if task.parent_session != subagent_session {
                            continue;
                        }
                        let _ = subagent_tx.send(UiEvent::Subagent {
                            task_id: task.task_id,
                            state: task.state,
                            detail: task.detail,
                        });
                    }
                });
                // Ask the server for its real window on every send. The model can be
                // switched underneath us, which restarts llama-server with a new
                // --ctx-size, so a value sampled once at startup goes stale and the
                // governor starts building prompts the server rejects with 400.
                let probed = if remote_spec.is_none() {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        harness_engine::governor::probe_model(&endpoint, &model),
                    )
                    .await
                    .ok()
                    .and_then(|result| result.ok())
                } else {
                    None
                };
                let remote_defaults = remote_spec.map(|spec| spec.defaults_with(remote_profile.as_ref()));
                let model_ctx = remote_defaults
                    .map(|defaults| defaults.context_limit)
                    .or_else(|| probed.as_ref().map(|info| info.n_ctx))
                    .unwrap_or(32_768);
                let model_slots = if remote_spec.is_some() {
                    1
                } else {
                    probed.as_ref().map(|info| info.slots).unwrap_or(1)
                };
                let local_context = if remote_spec.is_some() {
                    model_ctx
                } else {
                    std::env::var("HARNESS_CONTEXT_LIMIT")
                        .ok()
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(model_ctx)
                };
                let mode = if plan_mode {
                    harness_engine::agent::AgentMode::Chat
                } else if orchestrator {
                    harness_engine::agent::AgentMode::Orchestrator
                } else {
                    harness_engine::agent::AgentMode::Chat
                };
                // 12k slots need a smaller completion reservation: 1536 still
                // lets a 9.5k prompt sit close to the ceiling, and older
                // builds used 2048. 1024 gives a 10496-token prompt budget.
                let overrides = harness_engine::tunables::load("vega");
                let mut tunables = harness_engine::agent::SessionTunables::for_mode(mode)
                    .resolve(overrides.max_steps.filter(|value| *value > 0), overrides.max_tokens.filter(|value| *value > 0), None);
                if let Some(value) = overrides.temperature.filter(|value| (0.0..=2.0).contains(value)) {
                    tunables.temperature = value;
                }
                if let Some(value) = overrides.max_children { tunables.max_children = value.min(16); }
                if let Some(value) = overrides.max_depth { tunables.max_depth = value.min(5); }
                let (max_tokens, temperature) = remote_defaults
                    .map(|defaults| (defaults.max_tokens, defaults.temperature))
                    .unwrap_or((tunables.max_tokens, tunables.temperature));
                let (max_depth, max_children) =
                    delegation_limits(orchestrator, teamwork, plan_mode, &tunables);
                let tool_profile =
                    ToolProfile::parse(&configured_tool_profile).unwrap_or_default();
                let mut scopes = ToolScopes {
                    allow: remote_profile
                        .as_ref()
                        .and_then(|profile| profile.allow_tools.clone())
                        .unwrap_or_default(),
                    deny: remote_profile
                        .as_ref()
                        .and_then(|profile| profile.deny_tools.clone())
                        .unwrap_or_default(),
                    rules: Vec::new(),
                };
                let policy = permission_policy(&permission_mode, plan_mode, &mut scopes);
                let provider = ProviderSettings::new(
                    endpoint,
                    model.clone(),
                    remote_api_key,
                    remote_spec.is_some(),
                    local_context,
                    max_tokens,
                    temperature,
                );
                let config = ConfigBuilder::new(
                    provider,
                    workspace,
                    data,
                    Arc::new(UiApprover { tx: tx.clone(), auto: approval_auto.clone() }),
                )
                .with_tunables(tunables)
                .with_max_tokens(max_tokens)
                .with_temperature(temperature)
                .with_max_depth(max_depth)
                .with_max_children(max_children)
                .with_policy(policy)
                .with_plugins(plugins)
                .with_mcp(mcp_servers)
                .with_scopes(scopes)
                .with_tool_profile(tool_profile)
                .with_reasoning_effort(reasoning_effort)
                .with_disabled_skills(disabled_skills)
                .with_disabled_plugins(disabled_plugins)
                .with_model_info(ModelInfo { model, n_ctx: model_ctx, slots: model_slots })
                .with_cancel(Some(cancel))
                .with_mode(mode)
                .with_web(web_research)
                .with_documents(documents_enabled)
                .with_allow_downloads(web_research)
                .with_hide_tool_result_get(true)
                .build();
                let mut sink = Sink(tx.clone());
                let task_prompt = if plan_mode {
                    format!("[Plan mode: read-only. Do not edit files or run shell commands. Explore, inspect, and produce a concrete plan with risks and next steps.]\n\n{request}")
                } else {
                    request.clone()
                };
                let outcome = run_with_images(config, &session, &task_prompt, history, images, &mut sink).await;
                subagent_forward.abort();
                match outcome {
                    Ok(_) => { let _ = tx.send(UiEvent::Done); }
                    Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); }
                }
            });
            st.task = Some(handle);
            drop(st);
            let _ = session_list_send;
        });

        let spell_toggle_adapter = spell_adapter.clone();
        let spell_toggle_button = spell.clone();
        spell.connect_toggled(move |button| {
            spell_toggle_adapter.set_enabled(button.is_active());
            if button.is_active() { spell_toggle_button.add_css_class("suggested-action"); } else { spell_toggle_button.remove_css_class("suggested-action"); }
        });

        let plan_state = state.clone();
        plan.connect_toggled(move |button| {
            plan_state.borrow_mut().plan_mode = button.is_active();
            if button.is_active() { button.add_css_class("suggested-action"); } else { button.remove_css_class("suggested-action"); }
        });

        let context = gtk::GestureClick::new();
        context.set_button(3);
        context.set_propagation_phase(gtk::PropagationPhase::Capture);
        let context_entry = entry.clone();
        let context_buffer = source_buffer.clone();
        let context_adapter = spell_adapter.clone();
        context.connect_pressed(move |_, _, x, y| {
            // The gesture reports widget coordinates; iter_at_location expects
            // buffer coordinates. Without this conversion the top margin and
            // padding offset the hit test, so the cursor lands a line above
            // the word that was clicked.
            let (bx, by) = context_entry.window_to_buffer_coords(
                gtk::TextWindowType::Widget,
                x as i32,
                y as i32,
            );
            if let Some(iter) = context_entry.iter_at_location(bx, by) {
                let inside_selection = context_buffer.selection_bounds()
                    .map(|(start, end)| iter.offset() >= start.offset() && iter.offset() <= end.offset())
                    .unwrap_or(false);
                if !inside_selection {
                    context_buffer.place_cursor(&iter);
                }
                let _ = &context_adapter;
            }
        });
        entry.add_controller(context);

        let input_changed_button = spell.clone();
        let input_changed_available = spell_available;
        entry.buffer().connect_changed(move |buffer| {
            let has_text = !buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).trim().is_empty();
            input_changed_button.set_sensitive(has_text && input_changed_available);
            if has_text && input_changed_available { input_changed_button.add_css_class("suggested-action"); }
            else { input_changed_button.remove_css_class("suggested-action"); }
        });

        let send_key = send.clone();
        let key = gtk::EventControllerKey::new();
        let input_key = entry.clone();
        key.connect_key_pressed(move |_, keyval, _, state| {
            if keyval == gtk::gdk::Key::Return && !state.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                let _ = input_key;
                send_key.emit_clicked();
                gtk::glib::Propagation::Stop
            } else { gtk::glib::Propagation::Proceed }
        });
        entry.add_controller(key);

        let state_stop = state.clone();
        let status_stop = status.clone();
        let text_stop = text.clone();
        let chat_view_stop = chat_view.clone();
        stop.connect_clicked(move |_| {
            let mut st = state_stop.borrow_mut();
            if let Some(cancel) = &st.cancel { cancel.store(true, Ordering::Relaxed); }
            if let Some(task) = st.task.take() { task.abort(); }
            if let Some(mark) = st.response_start.take() {
                let content = std::mem::take(&mut st.response_text);
                chat_view_stop.finish_assistant_with(&mark, &content);
            }
            st.busy = false;
            st.cancel = None;
            st.approval_session = false;
            st.approval_auto = None;
            status_stop.set_text("stopped");
        });

        let state_poll = state.clone();
        let text_poll = text.clone();
        let chat_view_poll = chat_view.clone();
        let status_poll = status.clone();

        let window_poll = window.clone();
        let session_list_poll = session_list.clone();
        let subagent_section_poll = subagent_section.clone();
        let subagent_heading_poll = subagent_heading.clone();
        let subagent_list_poll = subagent_list.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            let mut st = state_poll.borrow_mut();
            let mut events = Vec::new();
            let mut subagents_changed = false;
            if let Some(rx) = &mut st.rx { while let Ok(event) = rx.try_recv() { events.push(event); } }
            for event in events {
                // Match Altair: the work-detail level governs how much of the
                // reasoning and tool output is shown while the answer streams.
                chat_view_poll.set_work_detail(st.work_detail);
                chat_view_poll.set_show_tool_calls(st.show_tool_calls);
                match event {
                    UiEvent::Session(id) => { st.session = Some(id); }
                    UiEvent::Token(text) => {
                        st.response_text.push_str(&text);
                        chat_view_poll.append_text(&text);
                    }
                    UiEvent::Reasoning(text) => {
                        if let Some((_, label)) = &st.reasoning_row {
                            let mut current = label.text().to_string();
                            current.push_str(&text);
                            label.set_text(&current);
                        } else {
                            let (expander, label) = chat_view_poll.add_reasoning(&text);
                            st.reasoning_row = Some((expander, label));
                        }
                    }
                    UiEvent::ToolCall { name, arguments } => {
                        let card = chat_view_poll.add_tool(&name, &arguments);
                        st.tool_rows.push(card);
                    }
                    UiEvent::ToolResult(result) => {
                        if let Some(card) = st.tool_rows.last() {
                            chat_view_poll.set_tool_result(card, &result);
                        }
                    }
                    UiEvent::Subagent { task_id, state, detail } => {
                        if let Some(entry) = st.subagents.iter_mut().find(|entry| entry.task_id == task_id) {
                            entry.state = state;
                            entry.detail = detail;
                        } else {
                            st.subagents.push(SubagentInfo { task_id, state, detail });
                        }
                        subagents_changed = true;
                    }
                    UiEvent::LoopDiagnostic { kind, detail } => {
                        let label = loop_kind_label(&kind);
                        let banner = st.loop_banner.clone();
                        st.loop_diagnostic = Some(LoopDiagnostic { kind, detail });
                        if let Some(banner) = banner {
                            banner.set_title(&format!("Agent loop detected — {label}"));
                            banner.set_revealed(true);
                        }
                        status_poll.set_text(&format!("loop guard: {label} — click Diagnose"));
                    }
                    UiEvent::ContextRequest {
                        session,
                        required,
                        current_limit,
                        responder,
                    } => {
                        let context_cap = std::env::var("HARNESS_CONTEXT_LIMIT")
                            .ok()
                            .and_then(|value| value.parse::<usize>().ok());
                        let can_promote = !st.remote_enabled
                            && st.memory_profile == MemoryProfile::Default
                            && !st.memory_profile_switching
                            && current_limit < LONG_CONTEXT_TOKENS
                            && context_cap.map_or(true, |cap| cap >= LONG_CONTEXT_TOKENS);
                        if !can_promote {
                            let _ = responder.send(None);
                        } else {
                            st.memory_profile_switching = true;
                            begin_memory_profile_switch(
                                state_poll.clone(),
                                status_poll.clone(),
                                MemoryProfile::Long,
                                Some(session),
                                Some(responder),
                            );
                            status_poll.set_text(&format!(
                                "Prompt is near the default limit ({required} tokens); expanding this chat's memory profile…"
                            ));
                        }
                    }
                    UiEvent::Approval { request, responder } => {
                        if st.approval_session {
                            let _ = responder.send(true);
                        } else {
                            // Native dialog, but with a bounded body so a large
                            // tool payload cannot push the buttons off screen.
                            let body = harness_gtk::approval::approval_body(&request.name, &request.arguments, &request.reason);
                            let dialog = adw::MessageDialog::new(Some(&window_poll), Some("Approval required"), Some(&body));
                            dialog.add_response("deny", "Deny");
                            dialog.add_response("session", "Until done");
                            dialog.add_response("approve", "Approve");
                            dialog.set_default_response(Some("session"));
                            dialog.set_response_appearance("session", adw::ResponseAppearance::Suggested);
                            dialog.set_response_appearance("deny", adw::ResponseAppearance::Destructive);
                            let chat_view_approval = chat_view_poll.clone();
                            let status_approval = status_poll.clone();
                            let pending = Rc::new(RefCell::new(Some((request, responder))));
                            let pending_click = pending.clone();
                            let state_approval = state_poll.clone();
                            dialog.connect_response(None, move |_, response| {
                                let approved = response == "approve" || response == "session";
                                if response == "session" {
                                    {
                                        let mut st = state_approval.borrow_mut();
                                        st.approval_session = true;
                                        if let Some(auto) = st.approval_auto.as_ref() {
                                            auto.store(true, Ordering::SeqCst);
                                        }
                                    }
                                    chat_view_approval.append_text(
                                        "\n[auto-approving tool calls until this run finishes]\n",
                                    );
                                    status_approval.set_text("auto-approving tool calls until done");
                                }
                                if let Some((_, responder)) = pending_click.borrow_mut().take() { let _ = responder.send(approved); }
                            });
                            dialog.present();
                        }
                    }
                    UiEvent::Done => {
                        let content = std::mem::take(&mut st.response_text);
                        let response = if let Some(mark) = st.response_start.take() {
                            chat_view_poll.finish_assistant_with(&mark, &content);
                            Some(content)
                        } else { None };
                        if let Some((expander, label)) = st.reasoning_row.take() {
                            chat_view_poll.finish_reasoning(&expander, &label);
                        }
                        if st.collapse_work == "completion" { chat_view_poll.collapse_work(); }
                        let session = st.session.clone();
                        st.busy = false; st.cancel = None; st.task = None; st.approval_session = false; st.approval_auto = None; status_poll.set_text("ready");
                        if let (Some(session), Some(content)) = (session, response) {
                            add_message_actions(&chat_view_poll, &window_poll, &session, usize::MAX, &content, &state_poll, &session_list_poll, &status_poll);
                        }
                    }
                    UiEvent::Error(error) => { st.busy = false; st.task = None; st.approval_session = false; st.approval_auto = None; st.response_text.clear(); status_poll.set_text(&error); chat_view_poll.append_text(&format!("\nError: {error}\n")); }
                    UiEvent::ModelReady(name) => {
                        if !name.trim().is_empty() { st.model = name; }
                        st.model_pending = false;
                        if !st.busy { status_poll.set_text("model ready"); }
                    }
                    UiEvent::ModelFailed(message) => {
                        st.model_pending = false;
                        st.model.clear();
                        status_poll.set_text(&format!("local model failed to start: {message}"));
                    }
                }
            }
            drop(st);
            if subagents_changed {
                refresh_subagent_panel(
                    &state_poll,
                    &subagent_section_poll,
                    &subagent_heading_poll,
                    &subagent_list_poll,
                );
            }
            let (runtime, data) = { let st = state_poll.borrow(); (st.runtime.clone(), st.data.clone()) };
            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                if sessions.len() != state_poll.borrow().sessions.len() { state_poll.borrow_mut().sessions = sessions.clone(); refresh_sessions(&state_poll, &session_list_poll); }
            }
            gtk::glib::ControlFlow::Continue
        });

        let state_new = state.clone();
        let chat_view_new = chat_view.clone();
        let title_new = chat_title.clone();
        let list_new = session_list.clone();
        let attachment_new = attachment_label.clone();
        new_chat.connect_clicked(move |_| {
            {
                let mut st = state_new.borrow_mut();
                st.session = None;
                clear_last_session(&st.data);
                st.approval_session = false;
                st.approval_auto = None;
                st.response_start = None;
                st.response_text.clear();
                st.reasoning_row = None;
                st.tool_rows.clear();
                st.attachments.clear();
                st.images.clear();
            }
            chat_view_new.clear();
            title_new.set_text("New chat");
            attachment_new.set_text("");
            list_new.unselect_all();
        });
        let window_mcp = window.clone();
        let state_mcp = state.clone();
        let active_mcp = active_panel.clone();
        mcp_button.connect_clicked(move |_| {
            if let Some(old) = active_mcp.borrow_mut().take() { old.close(); }
            let panel = adw::Window::builder().title("MCP").transient_for(&window_mcp).default_width(560).default_height(480).build();
            let toolbar = adw::ToolbarView::new();
            let active_panel: Rc<RefCell<Option<adw::Window>>> = Rc::new(RefCell::new(None));
        let header = adw::HeaderBar::new();
            let reload = gtk::Button::with_label("Reload");
            header.pack_end(&reload);
            toolbar.add_top_bar(&header);
            let list = gtk::ListBox::new();
            {
                let st = state_mcp.borrow();
                fill_mcp(&list, &st.mcp_servers, &st.mcp_failures, &state_mcp);
            }
            let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
            toolbar.set_content(Some(&scroll));
            panel.set_content(Some(&toolbar));
            let state_reload = state_mcp.clone();
            let list_reload = list.clone();
            reload.connect_clicked(move |_| {
                let path = state_reload.borrow().mcp_path.clone();
                let runtime = state_reload.borrow().runtime.clone();
                if let Ok(load) = runtime.block_on(mcp::load(&path)) {
                    let servers = Arc::new(load.servers);
                    let failures = load.failures;
                    {
                        let mut st = state_reload.borrow_mut();
                        st.mcp_servers = servers;
                        st.mcp_failures = failures;
                    }
                    let st = state_reload.borrow();
                    fill_mcp(&list_reload, &st.mcp_servers, &st.mcp_failures, &state_reload);
                }
            });
            *active_mcp.borrow_mut() = Some(panel.clone());
            panel.present();
        });
        let window_tasks = window.clone();
        let state_tasks = state.clone();
        let active_tasks = active_panel.clone();
        tasks_button.connect_clicked(move |_| {
            if let Some(old) = active_tasks.borrow_mut().take() { old.close(); }
            let panel = adw::Window::builder().title("Tasks").transient_for(&window_tasks).default_width(680).default_height(560).build();
            let toolbar = adw::ToolbarView::new();
            toolbar.add_top_bar(&adw::HeaderBar::new());
            let create = gtk::Box::new(gtk::Orientation::Vertical, 4);
            create.set_margin_top(8); create.set_margin_bottom(8); create.set_margin_start(12); create.set_margin_end(12);
            let task_title = gtk::Entry::builder().placeholder_text("Task title").build();
            let task_prompt = gtk::Entry::builder().placeholder_text("Prompt").build();
            let task_time = gtk::Entry::builder().placeholder_text("09:00").build();
            let task_frequency = gtk::ComboBoxText::new();
            for value in ["daily", "weekdays", "weekly"] { task_frequency.append_text(value); }
            task_frequency.set_active(Some(0));
            let create_button = gtk::Button::with_label("Create task");
            create_button.add_css_class("suggested-action");
            create.append(&task_title); create.append(&task_prompt);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            line.append(&task_time); line.append(&task_frequency); line.append(&create_button);
            create.append(&line);
            let list = gtk::ListBox::new();
            let tasks = state_tasks.borrow().tasks.clone();
            for task in tasks {
                let row = gtk::ListBoxRow::new();
                let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
                content.append(&gtk::Label::new(Some(&task.title)));
                let meta = gtk::Label::new(Some(&format!("{} at {} · {}", task.frequency, task.time, if task.ended { "ended" } else if task.paused { "paused" } else { "active" })));
                meta.set_xalign(0.0);
                content.append(&meta);
                let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                let pause = gtk::Button::with_label(if task.paused { "Resume" } else { "Pause" });
                let end = gtk::Button::with_label("End");
                let remove = gtk::Button::with_label("Delete");
                controls.append(&pause); controls.append(&end); controls.append(&remove);
                content.append(&controls);
                row.set_child(Some(&content)); list.append(&row);
                let id = task.id.clone();
                let state_pause = state_tasks.clone(); let meta_pause = meta.clone(); let pause_clone = pause.clone();
                pause.connect_clicked(move |_| {
                    let mut st = state_pause.borrow_mut();
                    if let Some(task) = st.tasks.iter_mut().find(|task| task.id == id) {
                        task.paused = !task.paused;
                        if !task.paused { task.ended = false; }
                        let paused = task.paused; let ended = task.ended;
                        meta_pause.set_text(&format!("{} at {} · {}", task.frequency, task.time, if ended { "ended" } else if paused { "paused" } else { "active" }));
                        pause_clone.set_label(if paused { "Resume" } else { "Pause" });
                    }
                    let path = st.data.join("automations.json");
                    let tasks = st.tasks.clone();
                    let _ = st.runtime.block_on(automations::save(&path, &tasks));
                });
                let id = task.id.clone();
                let state_end = state_tasks.clone(); let meta_end = meta.clone();
                end.connect_clicked(move |_| {
                    let mut st = state_end.borrow_mut();
                    if let Some(task) = st.tasks.iter_mut().find(|task| task.id == id) {
                        task.ended = true; task.paused = false;
                        meta_end.set_text(&format!("{} at {} · ended", task.frequency, task.time));
                    }
                    let path = st.data.join("automations.json");
                    let tasks = st.tasks.clone();
                    let _ = st.runtime.block_on(automations::save(&path, &tasks));
                });
                let id = task.id.clone();
                let state_remove = state_tasks.clone(); let list_remove = list.clone(); let row_remove = row.clone();
                remove.connect_clicked(move |_| {
                    let mut st = state_remove.borrow_mut();
                    st.tasks.retain(|task| task.id != id);
                    let path = st.data.join("automations.json");
                    let tasks = st.tasks.clone();
                    let _ = st.runtime.block_on(automations::save(&path, &tasks));
                    list_remove.remove(&row_remove);
                });
            }
            let state_create = state_tasks.clone();
            let title_create = task_title.clone(); let prompt_create = task_prompt.clone(); let time_create = task_time.clone();
            let frequency_create = task_frequency.clone(); let panel_create = panel.clone();
            create_button.connect_clicked(move |_| {
                let frequency = frequency_create.active_text().map(|value| value.to_string()).unwrap_or_else(|| "daily".into());
                match automations::create(title_create.text().to_string(), prompt_create.text().to_string(), frequency, time_create.text().to_string(), None, "prompt".into()) {
                    Ok(task) => {
                        let mut st = state_create.borrow_mut();
                        st.tasks.push(task);
                        let path = st.data.join("automations.json");
                        let tasks = st.tasks.clone();
                        let _ = st.runtime.block_on(automations::save(&path, &tasks));
                        drop(st);
                        panel_create.close();
                    }
                    Err(error) => eprintln!("task create: {error:#}"),
                }
            });
            let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&create); content.append(&scroll);
            toolbar.set_content(Some(&content));
            panel.set_content(Some(&toolbar));
            *active_tasks.borrow_mut() = Some(panel.clone());
            panel.present();
        });
        let window_files = window.clone();
        let state_files = state.clone();
        let active_files = active_panel.clone();
        files_button.connect_clicked(move |_| {
            if let Some(old) = active_files.borrow_mut().take() { old.close(); }
            let browser = adw::Window::builder().title("Files").transient_for(&window_files).default_width(760).default_height(640).build();
            let current = Rc::new(RefCell::new(state_files.borrow().workspace.clone()));
            let list = gtk::ListBox::new();
            let toolbar = adw::ToolbarView::new();
            let active_panel: Rc<RefCell<Option<adw::Window>>> = Rc::new(RefCell::new(None));
        let header = adw::HeaderBar::new();
            let up = gtk::Button::with_label("Up");
            let new_file = gtk::Button::with_label("New File");
            let new_folder = gtk::Button::with_label("New Folder");
            let rename = gtk::Button::with_label("Rename");
            let delete = gtk::Button::with_label("Delete");
            for button in [&up, &new_file, &new_folder, &rename, &delete] { header.pack_start(button); }
            toolbar.add_top_bar(&header);
            let path_label = gtk::Label::new(Some(&current.borrow().display().to_string()));
            path_label.set_xalign(0.0);
            path_label.set_margin_start(12); path_label.set_margin_end(12);
            let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&path_label); content.append(&scroll);
            toolbar.set_content(Some(&content));
            browser.set_content(Some(&toolbar));
            refresh_file_rows(&list, &current.borrow());

            let browser_open = browser.clone();
            let current_open = current.clone();
            let list_open = list.clone();
            list.connect_row_activated(move |_, row| {
                let path = std::path::PathBuf::from(row.widget_name().to_string());
                if path.is_dir() {
                    *current_open.borrow_mut() = path;
                    refresh_file_rows(&list_open, &current_open.borrow());
                } else {
                    show_preview(&browser_open, path);
                }
            });

            let current_up = current.clone(); let list_up = list.clone();
            up.connect_clicked(move |_| {
                if let Some(parent) = current_up.borrow().parent().map(|path| path.to_path_buf()) {
                    *current_up.borrow_mut() = parent;
                    refresh_file_rows(&list_up, &current_up.borrow());
                }
            });
            let browser_new_file = browser.clone(); let current_new_file = current.clone(); let list_new_file = list.clone();
            new_file.connect_clicked(move |_| {
                let dir = current_new_file.borrow().clone();
                let browser = browser_new_file.clone();
                let list_prompt = list_new_file.clone();
                let dir_prompt = dir.clone();
                prompt_name(&browser, "New file", "", move |name| {
                    if !name.trim().is_empty() { let _ = std::fs::write(dir_prompt.join(name.trim()), b""); refresh_file_rows(&list_prompt, &dir_prompt); }
                });
            });
            let browser_new_folder = browser.clone(); let current_new_folder = current.clone(); let list_new_folder = list.clone();
            new_folder.connect_clicked(move |_| {
                let dir = current_new_folder.borrow().clone();
                let browser = browser_new_folder.clone();
                let list_prompt = list_new_folder.clone();
                let dir_prompt = dir.clone();
                prompt_name(&browser, "New folder", "", move |name| {
                    if !name.trim().is_empty() { let _ = std::fs::create_dir_all(dir_prompt.join(name.trim())); refresh_file_rows(&list_prompt, &dir_prompt); }
                });
            });
            let browser_rename = browser.clone(); let current_rename = current.clone(); let list_rename = list.clone();
            rename.connect_clicked(move |_| {
                let Some(row) = list_rename.selected_row() else { return; };
                let source = std::path::PathBuf::from(row.widget_name().to_string());
                let initial = source.file_name().unwrap_or_default().to_string_lossy().to_string();
                let browser = browser_rename.clone();
                let list_prompt = list_rename.clone();
                let current_prompt = current_rename.clone();
                prompt_name(&browser, "Rename", &initial, move |name| {
                    if !name.trim().is_empty() { let _ = std::fs::rename(&source, source.with_file_name(name.trim())); refresh_file_rows(&list_prompt, &current_prompt.borrow()); }
                });
            });
            let current_delete = current.clone(); let list_delete = list.clone();
            delete.connect_clicked(move |_| {
                let Some(row) = list_delete.selected_row() else { return; };
                let path = std::path::PathBuf::from(row.widget_name().to_string());
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
                refresh_file_rows(&list_delete, &current_delete.borrow());
            });
            *active_files.borrow_mut() = Some(browser.clone());
            browser.present();
        });

        let window_images = window.clone();
        let state_images = state.clone();
        images_button.connect_clicked(move |_| {
            let workspace = state_images.borrow().workspace.clone();
            show_image_browser(&window_images, &workspace);
        });

        let window_help = window.clone();
        let state_help = state.clone();
        let active_help = active_panel.clone();
        help_button.connect_clicked(move |_| {
            if let Some(old) = active_help.borrow_mut().take() { old.close(); }
            let st = state_help.borrow();
            let panel = adw::Window::builder().title("Help").transient_for(&window_help).default_width(620).default_height(560).build();
            let toolbar = adw::ToolbarView::new();
            toolbar.add_top_bar(&adw::HeaderBar::new());
            let view = gtk::TextView::new();
            view.set_editable(false); view.set_wrap_mode(gtk::WrapMode::WordChar);
            view.set_left_margin(16); view.set_right_margin(16); view.set_top_margin(12);
            let failures = st.mcp_failures.iter().map(|failure| format!("{}: {}", failure.name, failure.error)).collect::<Vec<_>>().join("\n");
            let text = format!(
                "Vega\n\nVersion {}\nData: {}\nWorkspace: {}\nModel: {}\nEndpoint: {}\nMCP servers: {}\nTasks: {}\n\nTroubleshooting\n\n• Local model not responding: check that the llama.cpp server is running at the endpoint above.\n• MCP tool errors: open MCP and use Reload; verify host binaries exist.\n• Theme looks wrong: switch Theme → System, then choose a theme.\n• Command palette: press Ctrl+K.\n\nMCP failures:\n{}\n",
                env!("CARGO_PKG_VERSION"),
                st.data.display(), st.workspace.display(), if st.model.trim().is_empty() { "not connected" } else { st.model.as_str() }, st.endpoint, st.mcp_servers.len(), st.tasks.len(), if failures.is_empty() { "none".to_string() } else { failures }
            );
            view.buffer().set_text(&text);
            let scroll = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();
            toolbar.set_content(Some(&scroll));
            panel.set_content(Some(&toolbar));
            *active_help.borrow_mut() = Some(panel.clone());
            panel.present();
        });

        let window_models = window.clone();
        let state_models = state.clone();
        let active_models = active_panel.clone();
        let models_refresh = models_button.clone();
        models_button.connect_clicked(move |_| {
            if let Some(old) = active_models.borrow_mut().take() { old.close(); }
            let panel = adw::Window::builder().title("Models").transient_for(&window_models).default_width(720).default_height(620).build();
            let toolbar = adw::ToolbarView::new();
            let header = adw::HeaderBar::new();
            toolbar.add_top_bar(&header);
            let search = gtk::Entry::builder().placeholder_text("Search Hugging Face GGUF models…").hexpand(true).build();
            let search_button = gtk::Button::with_label("Hugging Face");
            let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            search_row.set_margin_top(8); search_row.set_margin_start(12); search_row.set_margin_end(12);
            search_row.append(&search); search_row.append(&search_button);
            let model_status = gtk::Label::new(Some(""));
            model_status.set_xalign(0.0); model_status.set_margin_start(12); model_status.set_margin_end(12); model_status.add_css_class("dim-label");
            let list = gtk::ListBox::new();
            let models_dir = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(".")).join(".local/share/llama.cpp/models");
            let current_model = state_models.borrow().model.clone();
            let selected_meta = std::fs::read_to_string(harness_engine::config_home().join("sirius-harness/selected-model.json")).ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .unwrap_or(serde_json::Value::Null);
            let selected_path = selected_meta.get("path").and_then(|path| path.as_str()).map(str::to_string);
            let model_list = modelctl_json(&["list"]).ok();
            let mut model_meta: std::collections::HashMap<String, serde_json::Value> = std::collections::HashMap::new();
            if let Some(entries) = model_list
                .as_ref()
                .and_then(|value| value.get("models"))
                .and_then(|value| value.as_array())
            {
                for entry in entries {
                    if let Some(path) = entry.get("path").and_then(serde_json::Value::as_str) {
                        model_meta.insert(path.to_string(), entry.clone());
                    }
                }
            }
            let mut models = Vec::new();
            let mut _vocab = Vec::new();
            collect_models(&models_dir, &mut models, &mut _vocab, 0);
            models.sort();
            let active_path = selected_path.as_ref().map(PathBuf::from).filter(|path| path.exists()).or_else(|| {
                models.iter().find(|path| is_active_model(&current_model, path)).cloned()
            });
            let mut total_bytes: u64 = models.iter().filter_map(|path| std::fs::metadata(path).ok()).map(|meta| meta.len()).sum();
            let mut total_models = models.len();
            if let Some(active) = active_path.as_ref() {
                if !models.contains(active) {
                    total_models += 1;
                    total_bytes += std::fs::metadata(active).map(|meta| meta.len()).unwrap_or(0);
                }
            }
            let summary = gtk::Label::new(Some(&format!(
                "{total_models} model(s) · {:.1} GB total",
                total_bytes as f64 / 1_073_741_824.0
            )));
            summary.set_xalign(0.0);
            summary.add_css_class("dim-label");
            summary.set_margin_start(8);
            summary.set_margin_top(6);
            summary.set_margin_bottom(2);
            list.append(&summary);
            if let Some(active) = active_path.as_ref() {
                let active_key = active.to_string_lossy().to_string();
                let active_meta = model_meta.get(&active_key);
                let name = selected_meta
                    .get("alias")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| active_meta.and_then(|entry| entry.get("alias")).and_then(serde_json::Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| active.file_name().unwrap_or_default().to_string_lossy().to_string());
                let size = std::fs::metadata(active).map(|meta| format!("{:.1} GB", meta.len() as f64 / 1_073_741_824.0)).unwrap_or_else(|_| "unknown size".into());
                let quant = active_meta
                    .and_then(|entry| entry.get("quant"))
                    .and_then(serde_json::Value::as_str);
                let context = selected_meta.get("ctx_size").and_then(serde_json::Value::as_u64);
                let projector = selected_model_projector();
                model_status.set_text(&format!("Active model: {name}"));
                let heading = gtk::Label::new(Some("Active model"));
                heading.set_xalign(0.0); heading.add_css_class("title-3"); heading.set_margin_start(8); heading.set_margin_top(10); heading.set_margin_bottom(4);
                list.append(&heading);
                let frame = gtk::Frame::new(None); frame.add_css_class("card"); frame.add_css_class("model-active"); frame.set_margin_start(8); frame.set_margin_end(8); frame.set_margin_top(4); frame.set_margin_bottom(8);
                let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.set_margin_top(10); content.set_margin_bottom(10); content.set_margin_start(12); content.set_margin_end(12);
                let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let title = gtk::Label::new(Some(&name)); title.set_xalign(0.0); title.set_selectable(true); title.add_css_class("heading"); title_row.append(&title);
                let badge = gtk::Label::new(Some("ACTIVE")); badge.add_css_class("active-badge"); badge.add_css_class("caption"); title_row.append(&badge);
                content.append(&title_row);
                let mut details = vec![size];
                if let Some(quant) = quant { details.push(quant.to_string()); }
                if let Some(context) = context { details.push(format!("{context} ctx")); }
                details.push(if projector.is_some() { "vision".to_string() } else { "no vision".to_string() });
                let meta = gtk::Label::new(Some(&details.join(" · "))); meta.set_xalign(0.0); meta.set_wrap(true); meta.set_selectable(true); meta.add_css_class("dim-label"); content.append(&meta);
                let file = gtk::Label::new(Some(&format!("File: {}", active.display()))); file.set_xalign(0.0); file.set_wrap(true); file.set_selectable(true); file.add_css_class("dim-label"); content.append(&file);
                let vision = projector.map(|projector| format!("Vision projector: {projector}")).unwrap_or_else(|| "Vision projector: none".to_string());
                let vision_label = gtk::Label::new(Some(&vision)); vision_label.set_xalign(0.0); vision_label.set_wrap(true); vision_label.set_selectable(true); vision_label.add_css_class("dim-label"); content.append(&vision_label);
                let active_controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                let restart = gtk::Button::with_label("Restart model"); restart.add_css_class("suggested-action");
                let panel_restart = panel.clone(); let status_restart = model_status.clone(); let state_restart = state_models.clone(); let refresh_restart = models_refresh.clone(); let path_restart = active.clone();
                restart.connect_clicked(move |_| switch_model(&panel_restart, &status_restart, &state_restart, &refresh_restart, path_restart.clone()));
                active_controls.append(&restart);
                let active_details = gtk::Button::with_label("Details");
                let path_active_details = active.clone();
                let panel_active_details = panel.clone();
                active_details.connect_clicked(move |_| {
                    show_model_details(&panel_active_details, &path_active_details);
                });
                active_controls.append(&active_details);

                // The active model used to have no Rename or Delete at all, so
                // the file you were most likely to want gone was the one you
                // could not touch. Rename is safe while it runs; delete is not,
                // so it is offered only after the model is switched away.
                let active_rename = gtk::Button::with_label("Rename");
                let path_active_rename = active.clone();
                let panel_active_rename = panel.clone();
                let status_active_rename = model_status.clone();
                let refresh_active_rename = models_refresh.clone();
                let title_active_rename = title.clone();
                active_rename.connect_clicked(move |_| {
                    let current = path_active_rename.file_stem().map(|v| v.to_string_lossy().to_string()).unwrap_or_default();
                    let extension = path_active_rename.extension().map(|v| v.to_string_lossy().to_string()).unwrap_or_default();
                    let path_target = path_active_rename.clone();
                    let panel_target = panel_active_rename.clone();
                    let status_target = status_active_rename.clone();
                    let refresh_target = refresh_active_rename.clone();
                    let title_target = title_active_rename.clone();
                    prompt_text(&panel_active_rename, "Rename model", &current, move |entered| {
                        let entered = entered.trim();
                        if entered.is_empty() { return; }
                        let Some(parent) = path_target.parent() else { return; };
                        let file_name = if extension.is_empty() { entered.to_string() } else { format!("{entered}.{extension}") };
                        let target = parent.join(&file_name);
                        if target == path_target { return; }
                        if target.exists() {
                            status_target.set_text(&format!("{} already exists", target.display()));
                            return;
                        }
                        match std::fs::rename(&path_target, &target) {
                            Ok(()) => {
                                title_target.set_text(&file_name);
                                status_target.set_text(&format!("Renamed to {file_name}. Restart the model to use the new name."));
                                refresh_target.emit_clicked();
                            }
                            Err(error) => {
                                let dialog = adw::MessageDialog::new(Some(&panel_target), Some("Rename failed"), Some(&format!("{error}")));
                                dialog.add_response("close", "Close");
                                dialog.present();
                            }
                        }
                    });
                });
                active_controls.append(&active_rename);

                let active_delete = gtk::Button::with_label("Delete");
                let path_active_delete = active.clone();
                let panel_active_delete = panel.clone();
                active_delete.connect_clicked(move |_| {
                    // Refuse while it is loaded: llama-server holds the file
                    // open, and removing it under a running process leaves the
                    // service pointing at nothing.
                    let dialog = adw::MessageDialog::new(
                        Some(&panel_active_delete),
                        Some("Switch model first"),
                        Some(&format!("{} is the active model.\n\nSwitch to another model, then delete it. Deleting a model that llama-server has loaded would leave the service pointing at a file that no longer exists.", path_active_delete.display())),
                    );
                    dialog.add_response("close", "Close");
                    dialog.present();
                });
                active_controls.append(&active_delete);

                content.append(&active_controls);
                frame.set_child(Some(&content)); list.append(&frame);
                models.retain(|path| path != active);
            } else {
                model_status.set_text("No active model detected; start llama-server and reopen Models.");
            }
            for (heading, files, selectable) in [("Installed models", models, true)] {
                if files.is_empty() { continue; }
                let heading = if heading == "Installed models" && active_path.is_some() { "Other installed models" } else { heading };
                let label = gtk::Label::new(Some(heading)); label.set_xalign(0.0); label.add_css_class("title-3"); label.set_margin_start(8); label.set_margin_top(10); label.set_margin_bottom(4); list.append(&label);
                for path in files {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let size = std::fs::metadata(&path).map(|meta| format!("{:.1} GB", meta.len() as f64 / 1_073_741_824.0)).unwrap_or_else(|_| "unknown size".into());
                    let stem = path.file_stem().map(|value| value.to_string_lossy().to_string()).unwrap_or_default();
                    let path_string = path.to_string_lossy().to_string();
                    let meta_entry = model_meta.get(&path_string);
                    let alias = meta_entry
                        .and_then(|entry| entry.get("alias"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| stem.clone());
                    let quant = meta_entry
                        .and_then(|entry| entry.get("quant"))
                        .and_then(serde_json::Value::as_str);
                    let projector = meta_entry
                        .and_then(|entry| entry.get("mmproj"))
                        .and_then(serde_json::Value::as_str);
                    let active = match selected_path.as_deref() {
                        Some(selected) => selected == path_string.as_str(),
                        None => is_active_model(&current_model, &path),
                    };
                    let frame = gtk::Frame::new(None); frame.add_css_class("card");
                    if active { frame.add_css_class("model-active"); } frame.set_margin_start(8); frame.set_margin_end(8); frame.set_margin_top(4); frame.set_margin_bottom(4);
                    let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.set_margin_top(10); content.set_margin_bottom(10); content.set_margin_start(12); content.set_margin_end(12);
                    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let title = gtk::Label::new(Some(&alias)); title.set_xalign(0.0); title.set_selectable(true); title.add_css_class("heading"); title_row.append(&title);
                    if active { let badge = gtk::Label::new(Some("ACTIVE")); badge.add_css_class("active-badge"); badge.add_css_class("caption"); title_row.append(&badge); }
                    content.append(&title_row);
                    let mut details = vec![size];
                    if let Some(quant) = quant { details.push(quant.to_string()); }
                    details.push(if projector.is_some() { "vision".to_string() } else { "no vision".to_string() });
                    let meta = gtk::Label::new(Some(&details.join(" · "))); meta.set_xalign(0.0); meta.set_wrap(true); meta.set_selectable(true); meta.add_css_class("dim-label"); content.append(&meta);
                    let file = gtk::Label::new(Some(&path_string)); file.set_xalign(0.0); file.set_wrap(true); file.set_selectable(true); file.add_css_class("dim-label"); content.append(&file);
                    if let Some(projector) = projector {
                        let vision = gtk::Label::new(Some(&format!("Vision projector: {projector}")));
                        vision.set_xalign(0.0); vision.set_wrap(true); vision.set_selectable(true); vision.add_css_class("dim-label");
                        content.append(&vision);
                    }
                    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                    let copy = gtk::Button::with_label("Copy name");
                    let name_copy = name.clone();
                    copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&name_copy); } });
                    controls.append(&copy);
                    let details = gtk::Button::with_label("Details");
                    let path_details = path.clone();
                    let panel_details = panel.clone();
                    details.connect_clicked(move |_| {
                        show_model_details(&panel_details, &path_details);
                    });
                    controls.append(&details);
                    if selectable {
                        let use_button = gtk::Button::with_label(if active { "Restart model" } else { "Use model" }); use_button.add_css_class("suggested-action");
                        controls.append(&use_button);
                        let title_click = gtk::GestureClick::new();
                        let title_button = use_button.clone();
                        title_click.connect_pressed(move |_, _, _, _| { title_button.emit_clicked(); });
                        title_row.add_controller(title_click);
                        let path_use = path.clone();
                        let state_use = state_models.clone();
                        let status_use = model_status.clone();
                        let panel_use = panel.clone();
                        let models_refresh_use = models_refresh.clone();
                        use_button.connect_clicked(move |_| {
                            let wait_dialog = adw::MessageDialog::new(
                                Some(&panel_use),
                                Some("Switching model"),
                                Some("llama-server is restarting. This dialog closes in 8 seconds; the model may take longer to load."),
                            );
                            wait_dialog.add_response("close", "Close");
                            wait_dialog.present();
                            let wait_auto_close = wait_dialog.clone();
                            gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(8), move || wait_auto_close.close());
                            let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
                            let alias = path_use.file_stem().unwrap_or_default().to_string_lossy().to_string();
                            status_use.set_text(&format!("Switching to {alias}… waiting for llama-server"));
                            let modelctl = home.join(".local/bin/sirius-harness-modelctl");
                            let path_string = path_use.to_string_lossy().to_string();
                            let (sender, receiver) = std::sync::mpsc::channel();
                            std::thread::spawn(move || {
                                let output = if modelctl.is_file() {
                                    std::process::Command::new(&modelctl).args(["select", &path_string]).output()
                                } else {
                                    std::process::Command::new("systemctl").args(["--user", "restart", "llama-server"]).output()
                                };
                                let result = match output {
                                    Ok(result) if result.status.success() => Ok(()),
                                    Ok(result) => Err(String::from_utf8_lossy(&result.stderr).trim().to_string()),
                                    Err(error) => Err(error.to_string()),
                                };
                                let _ = sender.send(result);
                            });
                            let state_poll = state_use.clone();
                            let status_poll = status_use.clone();
                            let panel_poll = panel_use.clone();
                            let wait_poll = wait_dialog.clone();
                            let refresh_poll = models_refresh_use.clone();
                            let alias_poll = alias.clone();
                            gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
                                match receiver.try_recv() {
                                    Ok(Ok(())) => {
                                        state_poll.borrow_mut().model = alias_poll.clone();
                                        status_poll.set_text(&format!("Switched to {alias_poll}"));
                                        wait_poll.close();
                                        panel_poll.close();
                                        refresh_poll.emit_clicked();
                                        gtk::glib::ControlFlow::Break
                                    }
                                    Ok(Err(error)) => {
                                        let message = if error.is_empty() { "llama-server did not restart".to_string() } else { error };
                                        status_poll.set_text(&format!("Switch failed: {message}"));
                                        wait_poll.close();
                                        let dialog = adw::MessageDialog::new(Some(&panel_poll), Some("Model switch failed"), Some(&message));
                                        dialog.add_response("close", "Close");
                                        dialog.present();
                                        gtk::glib::ControlFlow::Break
                                    }
                                    Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                                    Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk::glib::ControlFlow::Break,
                                }
                            });
                        });
                    }
                    let rename_button = gtk::Button::with_label("Rename"); controls.append(&rename_button);
                    let delete_button = gtk::Button::with_label("Delete"); controls.append(&delete_button);
                    content.append(&controls); frame.set_child(Some(&content)); list.append(&frame);

                    // Rename keeps the extension, so a .gguf stays a .gguf and
                    // llama.cpp still recognises it.
                    let path_rename = path.clone();
                    let panel_rename = panel.clone();
                    let status_rename = model_status.clone();
                    let refresh_rename = models_refresh.clone();
                    let title_rename = title.clone();
                    rename_button.connect_clicked(move |_| {
                        let current = path_rename.file_stem().map(|v| v.to_string_lossy().to_string()).unwrap_or_default();
                        let extension = path_rename.extension().map(|v| v.to_string_lossy().to_string()).unwrap_or_default();
                        let path_target = path_rename.clone();
                        let panel_target = panel_rename.clone();
                        let status_target = status_rename.clone();
                        let refresh_target = refresh_rename.clone();
                        let title_target = title_rename.clone();
                        prompt_text(&panel_rename, "Rename model", &current, move |entered| {
                            let entered = entered.trim();
                            if entered.is_empty() { return; }
                            let Some(parent) = path_target.parent() else { return; };
                            let file_name = if extension.is_empty() { entered.to_string() } else { format!("{entered}.{extension}") };
                            let target = parent.join(&file_name);
                            if target == path_target { return; }
                            if target.exists() {
                                status_target.set_text(&format!("{} already exists", target.display()));
                                return;
                            }
                            match std::fs::rename(&path_target, &target) {
                                Ok(()) => {
                                    title_target.set_text(&file_name);
                                    status_target.set_text(&format!("Renamed to {file_name}"));
                                    // Rebuild the list so the row carries the new path.
                                    refresh_target.emit_clicked();
                                }
                                Err(error) => {
                                    let dialog = adw::MessageDialog::new(Some(&panel_target), Some("Rename failed"), Some(&format!("{error}")));
                                    dialog.add_response("close", "Close");
                                    dialog.present();
                                }
                            }
                        });
                    });

                    // Delete asks first and reports a failure instead of
                    // removing the row and leaving the file on disk.
                    let path_delete = path.clone();
                    let frame_delete = frame.clone();
                    let list_delete = list.clone();
                    let panel_delete = panel.clone();
                    let status_delete = model_status.clone();
                    let refresh_delete = models_refresh.clone();
                    delete_button.connect_clicked(move |_| {
                        let dialog = adw::MessageDialog::new(
                            Some(&panel_delete),
                            Some("Delete model?"),
                            Some(&format!("Delete {}?\n\nThis removes the file from disk and cannot be undone.", path_delete.display())),
                        );
                        dialog.add_response("cancel", "Cancel");
                        dialog.add_response("delete", "Delete");
                        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                        let path_after = path_delete.clone();
                        let frame_after = frame_delete.clone();
                        let list_after = list_delete.clone();
                        let status_after = status_delete.clone();
                        let refresh_after = refresh_delete.clone();
                        dialog.connect_response(None, move |_, response| {
                            if response != "delete" { return; }
                            match std::fs::remove_file(&path_after) {
                                Ok(()) => {
                                    status_after.set_text("Model deleted");
                                    // `ListBox::remove` only accepts a ListBoxRow.
                                    // These rows are Frames appended directly, so it
                                    // logs "Tried to remove non-child" and leaves the
                                    // row on screen: the file was gone but the panel
                                    // still listed it. Rebuild from disk instead,
                                    // which drops the row and proves the panel
                                    // matches what is actually there.
                                    let _ = (&frame_after, &list_after);
                                    refresh_after.emit_clicked();
                                }
                                Err(error) => {
                                    // Leave the row in place: the file is still there.
                                    status_after.set_text(&format!("Delete failed: {error}"));
                                }
                            }
                        });
                        dialog.present();
                    });
                }
            }
            let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&search_row); content.append(&model_status); content.append(&scroll);
            toolbar.set_content(Some(&content));
            panel.set_content(Some(&toolbar));
            let search_button_clone = search_button.clone();
            let search_entry = search.clone();
            let search_status = model_status.clone();
            let search_parent = window_models.clone();
            search_button_clone.connect_clicked(move |_| {
                let query = search_entry.text().trim().to_string();
                if query.is_empty() { search_status.set_text("Enter a Hugging Face search query"); return; }
                search_status.set_text("Searching Hugging Face…");
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || { let _ = sender.send(modelctl_json(&["search", &query])); });
                let status_poll = search_status.clone();
                let parent_poll = search_parent.clone();
                gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
                    match receiver.try_recv() {
                        Ok(Ok(data)) => {
                            status_poll.set_text("");
                            show_hf_search(&parent_poll, &data);
                            gtk::glib::ControlFlow::Break
                        }
                        Ok(Err(error)) => { status_poll.set_text(&format!("Search failed: {error}")); gtk::glib::ControlFlow::Break }
                        Err(std::sync::mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk::glib::ControlFlow::Break,
                    }
                });
            });
            *active_models.borrow_mut() = Some(panel.clone());
            panel.present();
        });



        let window_settings = window.clone();
        let state_settings = state.clone();
        let active_settings = active_panel.clone();
        let provider_settings = theme_provider.clone();
        let file_settings = theme_file.clone();
        let font_settings = font_provider.clone();
        let font_file = harness_engine::config_home().join("sirius-harness/gtk-font");
        settings_button.connect_clicked(move |_| {
            if let Some(old) = active_settings.borrow_mut().take() { old.close(); }
            let st = state_settings.borrow();
            let harness_gtk::settings::SettingsShell { window: panel, header, page } = harness_gtk::settings::settings_window(
                &window_settings, "Settings", 700, 720, false, true,
            );
            let toolbar = adw::ToolbarView::new();
            toolbar.add_top_bar(&header);

            let about_group = adw::PreferencesGroup::new();
            about_group.set_title("About");
            let about = adw::ActionRow::new();
            about.set_title("Vega");
            about.set_subtitle(&format!("Version {}\nApplication ID: org.siriusos.Vega", env!("CARGO_PKG_VERSION")));
            about.set_subtitle_selectable(true);
            about_group.add(&about);
            page.add(&about_group);

            let appearance = adw::PreferencesGroup::new();
            appearance.set_title("Appearance");
            // Built-in themes first, then any custom schemes on disk.
            const BUILTINS: [(&str, Theme, &str); 12] = [
                ("System", Theme::System, "system"), ("Light", Theme::Light, "light"),
                ("Dark", Theme::Dark, "dark"), ("Sepia", Theme::Sepia, "sepia"),
                ("Golden Sand", Theme::SolarizedLight, "golden-sand"), ("Xterm", Theme::Xterm, "xterm"),
                ("Dracula", Theme::Dracula, "dracula"), ("Nord", Theme::Nord, "nord"),
                ("Catppuccin Frappe", Theme::CatppuccinFrappe, "catppuccin-frappe"),
                ("Everblush", Theme::Everblush, "everblush"), ("Horizon", Theme::Horizon, "horizon"),
                ("IR Black", Theme::IrBlack, "ir-black"),
            ];
            let home_settings = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
            let custom_list = harness_gtk::scheme::list_schemes(&custom_styles_dir(&home_settings));
            let theme_index = match st.theme {
                Theme::Custom => {
                    let active = st.custom_theme.clone();
                    custom_list.iter().position(|scheme| Some(&scheme.id) == active.as_ref())
                        .map(|index| BUILTINS.len() + index)
                        .unwrap_or(0)
                }
                other => BUILTINS.iter().position(|(_, theme, _)| *theme == other).unwrap_or(0),
            };
            let labels: Vec<&str> = BUILTINS.iter().map(|(name, _, _)| *name).collect();
            let provider_theme = provider_settings.clone();
            let file_theme = file_settings.clone();
            let state_theme = state_settings.clone();
            let custom_pick = custom_list.clone();
            let home_pick = home_settings.clone();
            let theme_row = harness_gtk::settings::theme_setting_row(
                &labels,
                &custom_list,
                theme_index,
                move |index| {
                    let (theme, custom_id, key) = match BUILTINS.get(index) {
                        Some((_, theme, key)) => (*theme, None, (*key).to_string()),
                        None => match custom_pick.get(index - BUILTINS.len()) {
                            Some(scheme) => (Theme::Custom, Some(scheme.id.clone()), format!("custom:{}", scheme.id)),
                            None => (Theme::System, None, "system".to_string()),
                        },
                    };
                    {
                        let mut st = state_theme.borrow_mut();
                        st.theme = theme;
                        st.custom_theme = custom_id.clone();
                    }
                    apply_theme_for_state(&state_theme, &provider_theme, &home_pick);
                    if let Some(parent) = file_theme.parent() { let _ = std::fs::create_dir_all(parent); }
                    let _ = std::fs::write(&file_theme, key);
                },
            );
            appearance.add(&theme_row);

            let (font_row, size_row) = harness_gtk::settings::font_setting_rows(
                font_settings.clone(),
                font_file.clone(),
            );
            appearance.add(&font_row);
            appearance.add(&size_row);

            // Interface scale, matching Altair's Appearance group.
            let zoom_file_row = harness_engine::config_home().join("sirius-harness/gtk-zoom");
            let current_zoom = std::fs::read_to_string(&zoom_file_row).ok()
                .and_then(|value| value.trim().parse::<u32>().ok())
                .unwrap_or(100);
            let zoom_file_apply = zoom_file_row.clone();
            let zoom_row = harness_gtk::settings::zoom_setting_row(current_zoom, move |percent| {
                apply_zoom(percent);
                if let Some(parent) = zoom_file_apply.parent() { let _ = std::fs::create_dir_all(parent); }
                let _ = std::fs::write(&zoom_file_apply, format!("{percent}\n"));
            });
            appearance.add(&zoom_row);

            let screen_model = gtk::StringList::new(&["Small", "Medium", "Large"]);
            let screen_row = adw::ComboRow::new();
            screen_row.set_title("Screen size");
            screen_row.set_model(Some(&screen_model));
            screen_row.set_selected(1);
            let window_size = window_settings.clone();
            screen_row.connect_selected_notify(move |row| {
                let (width, height) = match row.selected() { 0 => (900, 620), 2 => (1400, 950), _ => (1100, 760) };
                window_size.set_default_size(width, height);
                window_size.queue_resize();
            });
            appearance.add(&screen_row);
            page.add(&appearance);

            let agent_group = adw::PreferencesGroup::new();
            agent_group.set_title("Agent");

            let effort_row = adw::ActionRow::new();
            effort_row.set_title("Reasoning effort");
            effort_row.set_subtitle("Off keeps local thinking disabled; Low, High, and Max enable the model's reasoning path.");
            let effort_combo = gtk::ComboBoxText::new();
            for (id, label) in [("off", "Off"), ("low", "Low"), ("high", "High"), ("max", "Max")] {
                effort_combo.append(Some(id), label);
            }
            effort_combo.set_active_id(Some(&st.reasoning_effort));
            effort_combo.set_valign(gtk::Align::Center);
            let state_effort = state_settings.clone();
            effort_combo.connect_changed(move |combo| {
                let effort = combo.active_id().unwrap_or_else(|| "off".into()).to_string();
                state_effort.borrow_mut().reasoning_effort = effort;
                save_agent_settings(&state_effort);
            });
            effort_row.add_suffix(&effort_combo);
            agent_group.add(&effort_row);

            let tool_profile_row = adw::ActionRow::new();
            tool_profile_row.set_title("Tool profile");
            tool_profile_row.set_subtitle("Lean sends the core tools plus tool_search; optional tools and skills stay discoverable on demand. Full sends every tool and the full prompt. This is separate from Session permission.");
            let tool_profile_combo = gtk::ComboBoxText::new();
            for (id, label) in [("lean", "Lean (default)"), ("full", "Full")] {
                tool_profile_combo.append(Some(id), label);
            }
            tool_profile_combo.set_active_id(Some(&st.tool_profile));
            tool_profile_combo.set_valign(gtk::Align::Center);
            let state_tool_profile = state_settings.clone();
            tool_profile_combo.connect_changed(move |combo| {
                let tool_profile = combo
                    .active_id()
                    .unwrap_or_else(|| "lean".into())
                    .to_string();
                state_tool_profile.borrow_mut().tool_profile = tool_profile;
                save_agent_settings(&state_tool_profile);
            });
            tool_profile_row.add_suffix(&tool_profile_combo);
            agent_group.add(&tool_profile_row);

            let teamwork_row = adw::SwitchRow::new();
            teamwork_row.set_title("Agent teamwork");
            teamwork_row.set_subtitle("Allow subagent delegation in normal chats. Orchestrator mode always enables delegation.");
            teamwork_row.set_active(st.teamwork);
            let state_teamwork = state_settings.clone();
            teamwork_row.connect_active_notify(move |row| {
                state_teamwork.borrow_mut().teamwork = row.is_active();
                save_agent_settings(&state_teamwork);
            });
            agent_group.add(&teamwork_row);

            let web_row = adw::SwitchRow::new();
            web_row.set_title("Web research");
            web_row.set_subtitle("Allow web_search, web_fetch, and web_download. Results are untrusted; sources must be cited. Downloads require approval unless permission prompts are disabled.");
            web_row.set_active(st.web_research);
            let state_web = state_settings.clone();
            web_row.connect_active_notify(move |row| {
                state_web.borrow_mut().web_research = row.is_active();
                save_agent_settings(&state_web);
            });
            agent_group.add(&web_row);

            let documents_row = adw::SwitchRow::new();
            documents_row.set_title("Use documents in chat");
            documents_row.set_subtitle("Search files and folders explicitly added in Documents. Matches are sent as untrusted reference text; the index stays local.");
            documents_row.set_active(st.documents);
            let state_documents = state_settings.clone();
            documents_row.connect_active_notify(move |row| {
                state_documents.borrow_mut().documents = row.is_active();
                save_agent_settings(&state_documents);
            });
            agent_group.add(&documents_row);

            let permission_row = adw::ActionRow::new();
            permission_row.set_title("Session permission");
            permission_row.set_subtitle("Allowed actions, separate from Tool profile. Read Only inspects. Workspace write edits here. Accept edits asks for shell unless permission prompts are disabled. Full Access is session-only and requires confirmation.");
            let permission_combo = gtk::ComboBoxText::new();
            for (id, label) in [
                ("read-only", "Read Only"),
                ("workspace-write", "Workspace write"),
                ("accept-edits", "Accept edits (shell approval)"),
                ("full-access", "Full Access"),
            ] {
                permission_combo.append(Some(id), label);
            }
            permission_combo.set_active_id(Some(&st.permission_mode));
            permission_combo.set_valign(gtk::Align::Center);
            let state_permission = state_settings.clone();
            let window_permission = window_settings.clone();
            let permission_guard = Rc::new(Cell::new(false));
            let permission_guard_changed = permission_guard.clone();
            permission_combo.connect_changed(move |combo| {
                if permission_guard_changed.get() {
                    return;
                }
                let id = combo.active_id().unwrap_or_else(|| "workspace-write".into()).to_string();
                if id == "full-access" {
                    let current = state_permission.borrow().permission_mode.clone();
                    permission_guard_changed.set(true);
                    combo.set_active_id(Some(&current));
                    permission_guard_changed.set(false);
                    let dialog = adw::MessageDialog::new(
                        Some(&window_permission),
                        Some("Enable Full Access?"),
                        Some("Full Access allows host-level tools and tools outside the selected workspace. It is active for this session only and is not saved."),
                    );
                    dialog.add_response("cancel", "Cancel");
                    dialog.add_response("enable", "Accept risk");
                    dialog.set_response_appearance("enable", adw::ResponseAppearance::Destructive);
                    let state_dialog = state_permission.clone();
                    let combo_dialog = combo.clone();
                    let guard_dialog = permission_guard_changed.clone();
                    dialog.connect_response(None, move |_, response| {
                        if response == "enable" {
                            guard_dialog.set(true);
                            combo_dialog.set_active_id(Some("full-access"));
                            guard_dialog.set(false);
                            state_dialog.borrow_mut().permission_mode = "full-access".to_string();
                        }
                    });
                    dialog.present();
                    return;
                }
                let mut st = state_permission.borrow_mut();
                st.permission_mode = id.clone();
                st.permission_saved = id;
                drop(st);
                save_agent_settings(&state_permission);
            });
            permission_row.add_suffix(&permission_combo);
            agent_group.add(&permission_row);

            let prompt_row = adw::SwitchRow::new();
            prompt_row.set_title("Disable permission prompts");
            prompt_row.set_subtitle("On by default and shared by all four apps. Tools, shell commands, and web downloads run immediately without asking. Stop ends the run, but completed actions cannot be undone. The current permission mode's tool and sandbox limits still apply.");
            prompt_row.set_active(!harness_engine::permissions::prompt_permissions_enabled());
            prompt_row.connect_active_notify(move |row| {
                if let Err(error) = harness_engine::permissions::set_prompt_permissions_enabled(!row.is_active()) {
                    eprintln!("[prompt-permissions] could not save setting: {error:#}");
                }
            });
            agent_group.add(&prompt_row);

            // Work detail and collapse behaviour, matching Altair's Behavior
            // group. Without these Vega always used the default level, which
            // streamed the reasoning trace expanded in a narrow column.
            let work_row = adw::ActionRow::new();
            work_row.set_title("Work details");
            work_row.set_subtitle("Compact hides all work; Standard, Detailed, and Verbose control reasoning detail. Tool steps also require Show tool calls.");
            let work_combo = gtk::ComboBoxText::new();
            for (id, label) in [("compact", "Compact"), ("standard", "Standard"), ("detailed", "Detailed (default)"), ("verbose", "Verbose")] {
                work_combo.append(Some(id), label);
            }
            work_combo.set_active_id(Some(match st.work_detail {
                WorkDetail::Compact => "compact", WorkDetail::Standard => "standard",
                WorkDetail::Detailed => "detailed", WorkDetail::Verbose => "verbose",
            }));
            work_combo.set_valign(gtk::Align::Center);
            let state_work = state_settings.clone();
            work_combo.connect_changed(move |combo| {
                state_work.borrow_mut().work_detail = combo.active_id().as_deref().and_then(WorkDetail::parse).unwrap_or_default();
                save_work_settings(&state_work);
                apply_work_detail(state_work.borrow().work_detail);
            });
            work_row.add_suffix(&work_combo);
            agent_group.add(&work_row);

            let show_tools_row = adw::SwitchRow::new();
            show_tools_row.set_title("Show tool calls");
            show_tools_row.set_subtitle("Display tool steps in the chat. Off by default; reasoning remains controlled by Work details.");
            show_tools_row.set_active(st.show_tool_calls);
            let state_show_tools = state_settings.clone();
            show_tools_row.connect_active_notify(move |row| {
                let show = row.is_active();
                state_show_tools.borrow_mut().show_tool_calls = show;
                save_work_settings(&state_show_tools);
                apply_show_tool_calls(show);
            });
            agent_group.add(&show_tools_row);

            let collapse_row = adw::ActionRow::new();
            collapse_row.set_title("Collapse work details");
            collapse_row.set_subtitle("On completion closes work when the answer finishes; On next message keeps it open until you send again.");
            let collapse_combo = gtk::ComboBoxText::new();
            collapse_combo.append(Some("completion"), "On completion");
            collapse_combo.append(Some("next"), "On next message");
            collapse_combo.set_active_id(Some(&st.collapse_work));
            collapse_combo.set_valign(gtk::Align::Center);
            let state_collapse = state_settings.clone();
            collapse_combo.connect_changed(move |combo| {
                state_collapse.borrow_mut().collapse_work = combo.active_id().unwrap_or_else(|| "completion".into()).to_string();
                save_work_settings(&state_collapse);
            });
            collapse_row.add_suffix(&collapse_combo);
            agent_group.add(&collapse_row);
            let orchestrator_row = adw::SwitchRow::new();
            orchestrator_row.set_title("Orchestrator mode");
            orchestrator_row.set_subtitle(" Plans and delegates; it does not edit files directly.");
            orchestrator_row.set_active(st.orchestrator);
            let state_orchestrator = state_settings.clone();
            orchestrator_row.connect_active_notify(move |row| {
                let enabled = row.is_active();
                state_orchestrator.borrow_mut().orchestrator = enabled;
                let mode = if enabled {
                    harness_engine::agent::AgentMode::Orchestrator
                } else {
                    harness_engine::agent::AgentMode::Chat
                };
                let _ = mode.save();
            });
            agent_group.add(&orchestrator_row);

            let workers_row = adw::ActionRow::new();
            workers_row.set_title("Subagent workers");
            workers_row.set_subtitle("Subagents use accepting local models from ~/.config/worker-pool/workers.json when available; otherwise they fall back to the session model. Tools and file writes stay on this host.");
            agent_group.add(&workers_row);
            page.add(&agent_group);

            let remote_group = adw::PreferencesGroup::new();
            remote_group.set_title("Remote providers");
            remote_group.set_description(Some("Local-only is the default. Opt in to use a remote provider for chat requests."));
            let remote_status = gtk::Label::new(Some(if st.remote_enabled {
                "Remote providers enabled."
            } else {
                "Local-only mode."
            }));
            remote_status.set_xalign(0.0);
            remote_status.set_wrap(true);
            remote_status.add_css_class("dim-label");

            let remote_switch = adw::SwitchRow::new();
            remote_switch.set_title("Allow remote providers");
            remote_switch.set_subtitle("Enabling this permits remote API providers. Local llama.cpp remains the default.");
            remote_switch.set_active(st.remote_enabled);
            let state_remote_switch = state_settings.clone();
            let remote_switch_status = remote_status.clone();
            remote_switch.connect_active_notify(move |row| {
                let enabled = row.is_active();
                match harness_engine::providers::set_remote_opt_in(enabled) {
                    Ok(()) => {
                        state_remote_switch.borrow_mut().remote_enabled = enabled;
                        remote_switch_status.set_text(if enabled {
                            "Remote providers enabled. Save a provider, then new chat requests use it."
                        } else {
                            "Local-only mode."
                        });
                        apply_remote_runtime_policy(&state_remote_switch);
                    }
                    Err(error) => {
                        remote_switch_status.set_text(&format!("Could not change remote-provider mode: {error:#}"));
                    }
                }
            });
            remote_group.add(&remote_switch);

            let remote_stop_local_row = adw::SwitchRow::new();
            remote_stop_local_row.set_title("Stop local llama-server while remote mode is enabled");
            remote_stop_local_row.set_subtitle("Stops the local model service when remote mode is on, and starts it again when returning to local mode. A running chat is never interrupted.");
            remote_stop_local_row.set_active(st.remote.stop_local);
            let state_stop_local_switch = state_settings.clone();
            remote_stop_local_row.connect_active_notify(move |row| {
                let settings = {
                    let mut st = state_stop_local_switch.borrow_mut();
                    st.remote.stop_local = row.is_active();
                    st.remote.clone()
                };
                let _ = save_remote_settings(&settings);
                apply_remote_runtime_policy(&state_stop_local_switch);
            });
            remote_group.add(&remote_stop_local_row);

            let initial_remote = st.remote.clone();
            let initial_spec = remote_provider_spec(&initial_remote);
            let remote_provider_row = adw::ActionRow::new();
            remote_provider_row.set_title("Provider");
            remote_provider_row.set_subtitle("Built-in provider or a custom OpenAI-compatible endpoint.");
            let remote_combo = gtk::ComboBoxText::new();
            for spec in harness_engine::providers::PROVIDERS.iter().filter(|spec| spec.id != "local") {
                remote_combo.append(Some(spec.id), spec.label);
            }
            remote_combo.set_active_id(Some(initial_remote.provider.as_str()));
            remote_provider_row.add_suffix(&remote_combo);
            remote_group.add(&remote_provider_row);

            let remote_profile_row = adw::ActionRow::new();
            remote_profile_row.set_title("Managed profile");
            remote_profile_row.set_subtitle("A custom provider profile from the manager. When selected, it overrides the compact provider fields.");
            let remote_profile_combo = gtk::ComboBoxText::new();
            remote_profile_combo.append(Some(""), "Use compact provider");
            for entry in &st.profiles {
                remote_profile_combo.append(Some(&entry.name), &entry.name);
            }
            let selected_profile = if st.profiles.iter().any(|entry| entry.name == initial_remote.profile) {
                initial_remote.profile.as_str()
            } else {
                ""
            };
            remote_profile_combo.set_active_id(Some(selected_profile));
            let state_profile_combo = state_settings.clone();
            remote_profile_combo.connect_changed(move |combo| {
                let state = state_profile_combo.borrow();
                if state.remote_profile_refreshing.get() {
                    return;
                }
                let profile = combo.active_id().map(|id| id.to_string()).unwrap_or_default();
                drop(state);
                state_profile_combo.borrow_mut().remote.profile = profile;
            });
            st.remote_profile_combo.set(Some(remote_profile_combo.clone()));
            remote_profile_row.add_suffix(&remote_profile_combo);
            remote_group.add(&remote_profile_row);

            let remote_manager_row = adw::ActionRow::new();
            remote_manager_row.set_title("Custom providers");
            remote_manager_row.set_subtitle("Add, edit, reorder, remove, or discover models for custom OpenAI-compatible providers.");
            let remote_manager_button = gtk::Button::with_label("Manage…");
            remote_manager_row.add_suffix(&remote_manager_button);
            remote_group.add(&remote_manager_row);
            let state_manager = state_settings.clone();
            let window_manager = window_settings.clone();
            remote_manager_button.connect_clicked(move |_| {
                show_provider_manager(&window_manager, &state_manager);
            });

            let remote_endpoint_entry = gtk::Entry::new();
            remote_endpoint_entry.set_text(if initial_remote.endpoint.trim().is_empty() {
                initial_spec.endpoint
            } else {
                initial_remote.endpoint.as_str()
            });
            remote_endpoint_entry.set_placeholder_text(Some("Provider endpoint"));
            let remote_endpoint_row = adw::ActionRow::new();
            remote_endpoint_row.set_title("Endpoint");
            remote_endpoint_row.add_suffix(&remote_endpoint_entry);
            remote_group.add(&remote_endpoint_row);

            let remote_model_entry = gtk::Entry::new();
            remote_model_entry.set_text(if initial_remote.model.trim().is_empty() {
                initial_spec.model
            } else {
                initial_remote.model.as_str()
            });
            remote_model_entry.set_placeholder_text(Some("Model id"));
            let remote_model_row = adw::ActionRow::new();
            remote_model_row.set_title("Model");
            remote_model_row.add_suffix(&remote_model_entry);
            remote_group.add(&remote_model_row);

            let remote_key_entry = gtk::Entry::new();
            remote_key_entry.set_visibility(false);
            remote_key_entry.set_placeholder_text(Some("Saved in the desktop keychain; leave blank to keep"));
            let remote_key_row = adw::ActionRow::new();
            remote_key_row.set_title("API key");
            remote_key_row.add_suffix(&remote_key_entry);
            remote_group.add(&remote_key_row);
            let remote_key_status = gtk::Label::new(Some(if remote_key_present(&initial_remote.provider) {
                "API key ready"
            } else {
                "API key missing"
            }));
            remote_key_status.set_xalign(0.0);
            remote_key_status.add_css_class("dim-label");
            remote_group.add(&remote_key_status);
            let remote_secrets_row = adw::ActionRow::new();
            remote_secrets_row.set_title("Secrets file");
            remote_secrets_row.set_subtitle(
                &harness_engine::providers::secrets_path()
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_else(|_| "unavailable".to_string()),
            );
            remote_secrets_row.set_subtitle_selectable(true);
            remote_group.add(&remote_secrets_row);

            let remote_combo_key_status = remote_key_status.clone();
            let remote_combo_status = remote_status.clone();
            let remote_combo_endpoint = remote_endpoint_entry.clone();
            let remote_combo_model = remote_model_entry.clone();
            remote_combo.connect_changed(move |combo| {
                let id = combo.active_id().unwrap_or_else(|| "deepseek".into()).to_string();
                if id != "custom" {
                    if let Some(spec) = harness_engine::providers::spec(&id) {
                        remote_combo_endpoint.set_text(spec.endpoint);
                        remote_combo_model.set_text(spec.model);
                    }
                }
                remote_combo_key_status.set_text(if remote_key_present(&id) {
                    "API key ready"
                } else {
                    "API key missing"
                });
                remote_combo_status.set_text("Provider changed; click Save remote provider.");
            });

            let remote_test_row = adw::ActionRow::new();
            remote_test_row.set_title("Test provider");
            remote_test_row.set_subtitle("Sends one minimal non-streaming chat request to validate the endpoint, model, protocol, and API key.");
            let remote_test = gtk::Button::with_label("Test");
            remote_test_row.add_suffix(&remote_test);
            remote_group.add(&remote_test_row);
            let remote_test_status = gtk::Label::new(None);
            remote_test_status.set_xalign(0.0);
            remote_test_status.set_wrap(true);
            remote_test_status.add_css_class("dim-label");
            remote_group.add(&remote_test_status);

            let remote_save_row = adw::ActionRow::new();
            remote_save_row.set_title("Save remote provider");
            let remote_save = gtk::Button::with_label("Save");
            remote_save.add_css_class("suggested-action");
            remote_save_row.add_suffix(&remote_save);
            remote_group.add(&remote_save_row);
            remote_group.add(&remote_status);
            page.add(&remote_group);

            let remote_save_state = state_settings.clone();
            let remote_save_combo = remote_combo.clone();
            let remote_save_endpoint = remote_endpoint_entry.clone();
            let remote_save_model = remote_model_entry.clone();
            let remote_save_key = remote_key_entry.clone();
            let remote_save_profile = remote_profile_combo.clone();
            let remote_save_status = remote_status.clone();
            let remote_save_key_status = remote_key_status.clone();
            let remote_test_state = state_settings.clone();
            let remote_test_profile = remote_profile_combo.clone();
            let remote_test_provider = remote_combo.clone();
            let remote_test_endpoint = remote_endpoint_entry.clone();
            let remote_test_model = remote_model_entry.clone();
            let remote_test_key = remote_key_entry.clone();
            let remote_test_button = remote_test.clone();
            let remote_test_label = remote_test_status.clone();
            remote_test.connect_clicked(move |_| {
                let profile = remote_test_profile
                    .active_id()
                    .map(|id| id.to_string())
                    .unwrap_or_default();
                let provider = remote_test_provider
                    .active_id()
                    .unwrap_or_else(|| "deepseek".into())
                    .to_string();
                test_remote_configuration(
                    &remote_test_state,
                    &profile,
                    &provider,
                    &remote_test_endpoint.text(),
                    &remote_test_model.text(),
                    &remote_test_key.text(),
                    &remote_test_label,
                    &remote_test_button,
                );
            });
            remote_save.connect_clicked(move |_| {
                let provider = remote_save_combo
                    .active_id()
                    .unwrap_or_else(|| "deepseek".into())
                    .to_string();
                let settings = RemoteProviderSettings {
                    provider: provider.clone(),
                    endpoint: remote_save_endpoint.text().to_string(),
                    model: remote_save_model.text().to_string(),
                    profile: remote_save_profile.active_id().map(|id| id.to_string()).unwrap_or_default(),
                    stop_local: remote_save_state.borrow().remote.stop_local,
                };
                let key = remote_save_key.text().to_string();
                if !key.trim().is_empty() {
                    let keychain_id = if provider == "custom" { "vega-custom" } else { provider.as_str() };
                    if let Err(error) = harness_engine::provider_manager::keychain_set(keychain_id, &key) {
                        remote_save_status.set_text(&format!("Could not save API key: {error:#}"));
                        return;
                    }
                    remote_save_key.set_text("");
                }
                match save_remote_settings(&settings) {
                    Ok(()) => {
                        remote_save_state.borrow_mut().remote = settings;
                        apply_remote_runtime_policy(&remote_save_state);
                        remote_save_status.set_text("Remote provider saved.");
                        remote_save_key_status.set_text(if remote_key_present(&provider) {
                            "API key ready"
                        } else {
                            "API key missing"
                        });
                    }
                    Err(error) => remote_save_status.set_text(&format!("Could not save remote provider: {error}")),
                }
            });

            let runtime_group = adw::PreferencesGroup::new();
            runtime_group.set_title("Local runtime");
            runtime_group.set_description(Some("Health, context, tuning and lifecycle for the local llama.cpp service."));
            let runtime_service = runtime_value_label();
            let runtime_active = runtime_value_label();
            let runtime_context = runtime_value_label();
            let runtime_quant = runtime_value_label();
            let runtime_slots = runtime_value_label();
            let runtime_vision = runtime_value_label();
            let runtime_tune = adw::ActionRow::new();
            runtime_tune.set_title("Last tune");
            runtime_tune.set_subtitle("No tune result yet.");
            runtime_tune.set_subtitle_selectable(true);
            for (title, value) in [
                ("Service", &runtime_service),
                ("Active model", &runtime_active),
                ("Context", &runtime_context),
                ("Quantization", &runtime_quant),
                ("Slots", &runtime_slots),
                ("Vision", &runtime_vision),
            ] {
                let row = adw::ActionRow::new();
                row.set_title(title);
                row.add_suffix(value);
                runtime_group.add(&row);
            }
            runtime_group.add(&runtime_tune);
            let runtime_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let runtime_refresh = gtk::Button::with_label("Refresh");
            let runtime_start = gtk::Button::with_label("Start");
            let runtime_stop = gtk::Button::with_label("Stop");
            let runtime_restart = gtk::Button::with_label("Restart");
            let runtime_check = gtk::Button::with_label("Setup check");
            runtime_buttons.append(&runtime_refresh);
            runtime_buttons.append(&runtime_start);
            runtime_buttons.append(&runtime_stop);
            runtime_buttons.append(&runtime_restart);
            runtime_buttons.append(&runtime_check);
            runtime_group.add(&runtime_buttons);
            let runtime_status = gtk::Label::new(None);
            runtime_status.set_xalign(0.0);
            runtime_status.set_wrap(true);
            runtime_status.add_css_class("dim-label");
            runtime_group.add(&runtime_status);
            let runtime_labels = RuntimeLabels {
                service: runtime_service,
                active: runtime_active,
                context: runtime_context,
                quant: runtime_quant,
                slots: runtime_slots,
                vision: runtime_vision,
                tune: runtime_tune,
                status: runtime_status,
            };
            let refresh_labels = runtime_labels.clone();
            runtime_refresh.connect_clicked(move |_| refresh_runtime_labels(&refresh_labels));
            let start_labels = runtime_labels.clone();
            let start_state = state_settings.clone();
            runtime_start.connect_clicked(move |_| {
                run_runtime_action("start", &start_labels, &start_state);
            });
            let stop_labels = runtime_labels.clone();
            let stop_state = state_settings.clone();
            let stop_window = window_settings.clone();
            runtime_stop.connect_clicked(move |_| {
                let dialog = adw::MessageDialog::new(
                    Some(&stop_window),
                    Some("Stop llama-server?"),
                    Some("Chats will fail until the local model service is started again."),
                );
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("stop", "Stop");
                dialog.set_response_appearance("stop", adw::ResponseAppearance::Destructive);
                let labels_dialog = stop_labels.clone();
                let state_dialog = stop_state.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "stop" {
                        run_runtime_action("stop", &labels_dialog, &state_dialog);
                    }
                });
                dialog.present();
            });
            let restart_labels = runtime_labels.clone();
            let restart_state = state_settings.clone();
            let restart_window = window_settings.clone();
            runtime_restart.connect_clicked(move |_| {
                let dialog = adw::MessageDialog::new(
                    Some(&restart_window),
                    Some("Restart llama-server?"),
                    Some("The current model will be reloaded."),
                );
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("restart", "Restart");
                dialog.set_response_appearance("restart", adw::ResponseAppearance::Suggested);
                let labels_dialog = restart_labels.clone();
                let state_dialog = restart_state.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "restart" {
                        run_runtime_action("restart", &labels_dialog, &state_dialog);
                    }
                });
                dialog.present();
            });
            let check_window = window_settings.clone();
            runtime_check.connect_clicked(move |_| {
                show_setup_check(&check_window);
            });
            refresh_runtime_labels(&runtime_labels);
            page.add(&runtime_group);

            let git_group = adw::PreferencesGroup::new();
            git_group.set_title("Git permissions");
            git_group.set_description(Some("Only repositories added here may run git add, commit and push. The list persists across restarts and updates."));
            let add_git_row = adw::ActionRow::new();
            add_git_row.set_title("Add repository…");
            add_git_row.set_subtitle("Choose a folder inside a Git checkout");
            let add_git_button = gtk::Button::with_label("Add");
            add_git_button.add_css_class("flat");
            add_git_row.add_suffix(&add_git_button);
            git_group.add(&add_git_row);
            let git_list = gtk::ListBox::new();
            git_list.set_selection_mode(gtk::SelectionMode::None);
            git_list.add_css_class("boxed-list");
            refresh_git_repository_list(&git_list);
            git_group.add(&git_list);
            let git_status = gtk::Label::new(None);
            git_status.set_xalign(0.0);
            git_status.set_wrap(true);
            git_status.add_css_class("dim-label");
            git_group.add(&git_status);
            page.add(&git_group);
            let git_window = window_settings.clone();
            let git_list_choose = git_list.clone();
            let git_status_choose = git_status.clone();
            add_git_button.connect_clicked(move |_| {
                let chooser = gtk::FileChooserNative::builder()
                    .title("Add Git repository")
                    .transient_for(&git_window)
                    .action(gtk::FileChooserAction::SelectFolder)
                    .build();
                let list_choose = git_list_choose.clone();
                let status_choose = git_status_choose.clone();
                chooser.connect_response(move |chooser, response| {
                    if response == gtk::ResponseType::Accept {
                        if let Some(path) = chooser.file().and_then(|file| file.path()) {
                            match harness_engine::permissions::add_git_repository(&path) {
                                Ok(repository) => {
                                    status_choose.set_text(&format!("Allowed {repository}"));
                                    refresh_git_repository_list(&list_choose);
                                }
                                Err(error) => status_choose.set_text(&format!("Could not add repository: {error:#}")),
                            }
                        }
                    }
                    chooser.destroy();
                });
                chooser.show();
            });

            let skills_group = adw::PreferencesGroup::new();
            skills_group.set_title("Skills");
            if st.skills.is_empty() {
                let row = adw::ActionRow::new(); row.set_title("No skills found");
                skills_group.add(&row);
            }
            for (name, description) in st.skills.clone() {
                let row = adw::SwitchRow::new();
                row.set_title(&name);
                row.set_subtitle(&description);
                row.set_active(!st.disabled_skills.contains(&name));
                let state_toggle = state_settings.clone();
                let name_toggle = name.clone();
                row.connect_active_notify(move |row| {
                    {
                        let mut state = state_toggle.borrow_mut();
                        if row.is_active() { state.disabled_skills.remove(&name_toggle); }
                        else { state.disabled_skills.insert(name_toggle.clone()); }
                    }
                    save_disabled_settings(&state_toggle);
                });
                skills_group.add(&row);
            }
            page.add(&skills_group);

            let plugins_group = adw::PreferencesGroup::new();
            plugins_group.set_title("Plugins");
            if st.plugins.is_empty() {
                let row = adw::ActionRow::new(); row.set_title("No plugins installed");
                plugins_group.add(&row);
            }
            for plugin in st.plugins.iter() {
                let row = adw::SwitchRow::new();
                row.set_title(&plugin.name);
                row.set_subtitle(&plugin.description);
                row.set_active(!st.disabled_plugins.contains(&plugin.name));
                let state_toggle = state_settings.clone();
                let name_toggle = plugin.name.clone();
                row.connect_active_notify(move |row| {
                    {
                        let mut state = state_toggle.borrow_mut();
                        if row.is_active() { state.disabled_plugins.remove(&name_toggle); }
                        else { state.disabled_plugins.insert(name_toggle.clone()); }
                    }
                    save_disabled_settings(&state_toggle);
                });
                plugins_group.add(&row);
            }
            page.add(&plugins_group);

            // Mirror Altair's settings: list every configured MCP server with its
            // transport, tool count, and status, plus any server that failed to
            // load. `idle` is the healthy state for a lazily-spawned server.
            let mcp_group = adw::PreferencesGroup::new();
            mcp_group.set_title("MCP servers");
            for server in st.mcp_servers.iter() {
                let row = adw::ActionRow::new();
                row.set_title(&server.name);
                row.set_subtitle(&format!("{} \u{b7} {} tools \u{b7} {}", server.transport_name(), server.tools.len(), server.state()));
                row.set_subtitle_selectable(true);
                mcp_group.add(&row);
            }
            for failure in st.mcp_failures.iter() {
                let row = adw::ActionRow::new();
                row.set_title(&failure.name);
                row.set_subtitle(&failure.error);
                row.set_subtitle_selectable(true);
                mcp_group.add(&row);
            }
            if st.mcp_servers.is_empty() && st.mcp_failures.is_empty() {
                let row = adw::ActionRow::new();
                row.set_title("No MCP servers");
                row.set_subtitle(&st.mcp_path.display().to_string());
                mcp_group.add(&row);
            }
            page.add(&mcp_group);

            let tunables_group = adw::PreferencesGroup::new();
            tunables_group.set_title("Tunables");
            tunables_group.set_description(Some("Blank fields use the built-in default. Changes apply to the next message."));
            let current_tunables = harness_engine::tunables::load("vega");
            let chat_defaults = harness_engine::agent::SessionTunables::chat();
            let make_entry = |value: Option<String>, placeholder: &str| {
                let entry = gtk::Entry::new();
                entry.set_width_chars(10);
                entry.set_placeholder_text(Some(placeholder));
                if let Some(value) = value { entry.set_text(&value); }
                entry
            };
            let tokens_entry = make_entry(current_tunables.max_tokens.map(|value| value.to_string()), "Auto");
            let steps_entry = make_entry(current_tunables.max_steps.map(|value| value.to_string()), &chat_defaults.max_steps.to_string());
            let temperature_entry = make_entry(current_tunables.temperature.map(|value| value.to_string()), &chat_defaults.temperature.to_string());
            let children_entry = make_entry(current_tunables.max_children.map(|value| value.to_string()), "0");
            let depth_entry = make_entry(current_tunables.max_depth.map(|value| value.to_string()), "0");
            for (title, subtitle, entry) in [
                ("Max output tokens", "Blank = automatic from the model/server window. Reasoning and the final answer share this limit.", &tokens_entry),
                ("Max steps", "Blank = engine default; maximum agent turns per request", &steps_entry),
                ("Temperature", "Blank = engine default; sampling temperature 0.0–2.0", &temperature_entry),
                ("Max child agents", "Blank = engine default for orchestrator sessions", &children_entry),
                ("Max delegation depth", "Blank = engine default for orchestrator sessions", &depth_entry),
            ] {
                let row = adw::ActionRow::new();
                row.set_title(title);
                row.set_subtitle(subtitle);
                row.add_suffix(entry);
                tunables_group.add(&row);
            }
            let tunables_status = gtk::Label::new(Some(&format!("Overrides: {}", harness_engine::tunables::path().display())));
            tunables_status.set_xalign(0.0);
            tunables_status.add_css_class("dim-label");
            let tunables_actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let reset_tunables = gtk::Button::with_label("Use defaults");
            let save_tunables = gtk::Button::with_label("Save");
            save_tunables.add_css_class("suggested-action");
            tunables_actions.append(&reset_tunables);
            tunables_actions.append(&save_tunables);
            let actions_row = adw::ActionRow::new();
            actions_row.set_title("Apply to local sessions");
            actions_row.add_suffix(&tunables_actions);
            tunables_group.add(&actions_row);
            let status_row = adw::ActionRow::new();
            status_row.add_suffix(&tunables_status);
            tunables_group.add(&status_row);
            let entries_save = (tokens_entry.clone(), steps_entry.clone(), temperature_entry.clone(), children_entry.clone(), depth_entry.clone());
            let status_save = tunables_status.clone();
            save_tunables.connect_clicked(move |_| {
                let parse_u32 = |entry: &gtk::Entry, label: &str| -> Result<Option<u32>, String> {
                    let text = entry.text().to_string();
                    if text.trim().is_empty() { return Ok(None); }
                    text.trim().parse::<u32>().map(Some).map_err(|_| format!("{label} must be a whole number"))
                };
                let parse_usize = |entry: &gtk::Entry, label: &str| -> Result<Option<usize>, String> {
                    let text = entry.text().to_string();
                    if text.trim().is_empty() { return Ok(None); }
                    text.trim().parse::<usize>().map(Some).map_err(|_| format!("{label} must be a whole number"))
                };
                let result = (|| -> Result<(), String> {
                    let max_tokens = parse_u32(&entries_save.0, "Max output tokens")?;
                    let max_steps = parse_usize(&entries_save.1, "Max steps")?;
                    let temperature = {
                        let text = entries_save.2.text().to_string();
                        if text.trim().is_empty() { None } else {
                            Some(text.trim().parse::<f32>().map_err(|_| "Temperature must be a number".to_string())?)
                        }
                    };
                    if let Some(value) = max_tokens { if value == 0 || value > 65_536 { return Err("Max output tokens must be 1–65536".into()); } }
                    if let Some(value) = max_steps { if value == 0 || value > 1_000 { return Err("Max steps must be 1–1000".into()); } }
                    if let Some(value) = temperature { if !(0.0..=2.0).contains(&value) { return Err("Temperature must be 0.0–2.0".into()); } }
                    let value = harness_engine::tunables::AppTunables {
                        max_tokens,
                        max_steps,
                        temperature,
                        max_children: parse_usize(&entries_save.3, "Max child agents")?,
                        max_depth: parse_usize(&entries_save.4, "Max delegation depth")?,
                    };
                    harness_engine::tunables::save("vega", &value).map_err(|error| format!("Could not save tunables: {error}"))
                })();
                match result {
                    Ok(()) => status_save.set_text("Saved. Applies to the next message."),
                    Err(error) => status_save.set_text(&error),
                }
            });
            let entries_reset = (tokens_entry.clone(), steps_entry.clone(), temperature_entry.clone(), children_entry.clone(), depth_entry.clone());
            let status_reset = tunables_status.clone();
            reset_tunables.connect_clicked(move |_| {
                for entry in [&entries_reset.0, &entries_reset.1, &entries_reset.2, &entries_reset.3, &entries_reset.4] { entry.set_text(""); }
                match harness_engine::tunables::save("vega", &Default::default()) {
                    Ok(()) => status_reset.set_text("Using built-in defaults."),
                    Err(error) => status_reset.set_text(&format!("Could not reset: {error}")),
                }
            });
            page.add(&tunables_group);

            let diagnostics_group = adw::PreferencesGroup::new();
            diagnostics_group.set_title("Diagnostics");
            let diagnostic_spec = remote_provider_spec(&st.remote);
            let diagnostic_endpoint = if st.remote_enabled {
                if st.remote.endpoint.trim().is_empty() {
                    diagnostic_spec.endpoint.to_string()
                } else {
                    st.remote.endpoint.clone()
                }
            } else {
                st.endpoint.clone()
            };
            let diagnostic_model = if st.remote_enabled {
                if st.remote.model.trim().is_empty() {
                    diagnostic_spec.model.to_string()
                } else {
                    st.remote.model.clone()
                }
            } else if st.model.trim().is_empty() {
                "not connected".to_string()
            } else {
                st.model.clone()
            };
            for (title, subtitle) in [
                (
                    "Provider",
                    if st.remote_enabled {
                        format!("{} (remote)", diagnostic_spec.label)
                    } else {
                        "Local llama.cpp".to_string()
                    },
                ),
                ("Endpoint", diagnostic_endpoint),
                ("Model", diagnostic_model),
                ("Data directory", st.data.display().to_string()),
                ("MCP servers", format!("{} connected · {} failed", st.mcp_servers.len(), st.mcp_failures.len())),
            ] {
                let row = adw::ActionRow::new();
                row.set_title(title);
                row.set_subtitle(&subtitle);
                row.set_subtitle_selectable(true);
                row.add_suffix(&copy_button(&subtitle));
                diagnostics_group.add(&row);
            }
            page.add(&diagnostics_group);

            let help_group = adw::PreferencesGroup::new();
            help_group.set_title("Troubleshooting");
            let chat_help = if st.remote_enabled {
                "Check the remote provider key, endpoint, and model in Settings → Remote providers."
            } else {
                "Check that llama-server is running on the configured endpoint."
            };
            for (title, subtitle) in [
                ("Chat does not respond", chat_help),
                ("MCP tools fail", "Open MCP → Reload and verify the host binaries are installed."),
                ("Spelling does not work", "Ensure libspelling has a dictionary such as hunspell-en installed."),
                ("Model switch fails", "Use the Models panel and check the llama-server service log."),
            ] {
                let row = adw::ActionRow::new();
                row.set_title(title);
                row.set_subtitle(subtitle);
                row.set_subtitle_selectable(true);
                row.add_suffix(&copy_button(subtitle));
                help_group.add(&row);
            }
            page.add(&help_group);

            toolbar.set_content(Some(&page));
            panel.set_content(Some(&toolbar));
            *active_settings.borrow_mut() = Some(panel.clone());
            panel.present();
        });

        let palette_new = new_chat.clone();
        let palette_settings = settings_button.clone();
        let palette_models = models_button.clone();
        let palette_files = files_button.clone();
        let palette_images = images_button.clone();
        let palette_memory = memory_button.clone();
        let palette_documents = documents_button.clone();
        let palette_sync = sync_button.clone();
        let palette_performance = performance_button.clone();
        let palette_compare_models = compare_models_button.clone();
        let palette_library = library.clone();
        let palette_diagnostics = diagnostics_button.clone();
        let palette_mcp = mcp_button.clone();
        let palette_tasks = tasks_button.clone();
        let palette_help = help_button.clone();
        let palette_sidebar = sidebar_toggle.clone();
        let palette_input = entry.clone();
        let palette_window = window.clone();
        let palette_open = Rc::new(move || {
            let commands: Vec<(String, Box<dyn Fn()>)> = vec![
                ("New chat".into(), Box::new({ let button = palette_new.clone(); move || button.emit_clicked() })),
                ("Focus composer".into(), Box::new({ let input = palette_input.clone(); move || { input.grab_focus(); } })),
                ("Settings".into(), Box::new({ let button = palette_settings.clone(); move || button.emit_clicked() })),
                ("Models".into(), Box::new({ let button = palette_models.clone(); move || button.emit_clicked() })),
                ("Files".into(), Box::new({ let button = palette_files.clone(); move || button.emit_clicked() })),
                ("Images".into(), Box::new({ let button = palette_images.clone(); move || button.emit_clicked() })),
                ("Memory".into(), Box::new({ let button = palette_memory.clone(); move || button.emit_clicked() })),
                ("Documents".into(), Box::new({ let button = palette_documents.clone(); move || button.emit_clicked() })),
                ("Sync and sharing".into(), Box::new({ let button = palette_sync.clone(); move || button.emit_clicked() })),
                ("Performance dashboard".into(), Box::new({ let button = palette_performance.clone(); move || button.emit_clicked() })),
                ("Compare local models".into(), Box::new({ let button = palette_compare_models.clone(); move || button.emit_clicked() })),
                ("Library".into(), Box::new({ let button = palette_library.clone(); move || button.emit_clicked() })),
                ("Loop diagnostics".into(), Box::new({ let button = palette_diagnostics.clone(); move || button.emit_clicked() })),
                ("MCP servers".into(), Box::new({ let button = palette_mcp.clone(); move || button.emit_clicked() })),
                ("Tasks".into(), Box::new({ let button = palette_tasks.clone(); move || button.emit_clicked() })),
                ("Help".into(), Box::new({ let button = palette_help.clone(); move || button.emit_clicked() })),
                ("Toggle sidebar".into(), Box::new({ let toggle = palette_sidebar.clone(); move || toggle.set_active(!toggle.is_active()) })),
            ];
            show_command_palette(&palette_window, commands);
        });
        let palette_key = palette_open.clone();
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        key.connect_key_pressed(move |_, key, _, state| {
            if state.contains(gtk::gdk::ModifierType::CONTROL_MASK) && key == gtk::gdk::Key::k {
                palette_key();
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        window.add_controller(key);

        install_theme_watchers(&state, &theme_provider, &home);
        apply_theme_for_state(&state, &theme_provider, &home);
        let close_app = app.clone();
        window.connect_close_request(move |_| {
            close_app.quit();
            gtk::glib::Propagation::Proceed
        });
        window.present();
        let profile_state = state.clone();
        let profile_status = status.clone();
        gtk::glib::timeout_add_local(Duration::from_secs(2), move || {
            let should_reset = {
                let st = profile_state.borrow();
                st.memory_profile == MemoryProfile::Long
                    && !st.memory_profile_switching
                    && !st.busy
                    && st.memory_profile_session.as_deref() != st.session.as_deref()
            };
            if should_reset {
                {
                    let mut st = profile_state.borrow_mut();
                    if st.memory_profile_switching {
                        return gtk::glib::ControlFlow::Continue;
                    }
                    st.memory_profile_switching = true;
                }
                begin_memory_profile_switch(
                    profile_state.clone(),
                    profile_status.clone(),
                    MemoryProfile::Default,
                    None,
                    None,
                );
            }
            gtk::glib::ControlFlow::Continue
        });
        let restore_state = state.clone();
        let restore_list = session_list.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            let (id, valid) = {
                let st = restore_state.borrow();
                match load_last_session(&st.data) {
                    Some(id) => {
                        let valid = st.sessions.iter().any(|session| session.id == id);
                        (Some(id), valid)
                    }
                    None => (None, false),
                }
            };
            let Some(id) = id else { return; };
            if !valid {
                clear_last_session(&restore_state.borrow().data);
                return;
            }
            let mut child = restore_list.first_child();
            while let Some(row) = child {
                if row.widget_name().as_str() == id {
                    restore_list.emit_by_name::<()>("row-activated", &[&row]);
                    break;
                }
                child = row.next_sibling();
            }
        });
        if let Some(report) = update_notice.as_ref() {
            if report.updated() {
                let dialog = adw::MessageDialog::new(
                    Some(&window),
                    Some("Plugins and skills updated"),
                    Some(&report.summary()),
                );
                dialog.add_response("ok", "OK");
                dialog.present();
            }
        }
        let state_idle = state.clone();
        let list_idle = session_list.clone();
        gtk::glib::idle_add_local_once(move || { refresh_sessions(&state_idle, &list_idle); });
        let state_tick = state.clone();
        let list_tick = session_list.clone();
        gtk::glib::timeout_add_seconds_local(2, move || {
            let (runtime, data) = { let st = state_tick.borrow(); (st.runtime.clone(), st.data.clone()) };
            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                let changed = {
                    let current = &state_tick.borrow().sessions;
                    current.len() != sessions.len() || current.iter().zip(sessions.iter()).any(|(a, b)| a.id != b.id || a.title != b.title || a.pinned != b.pinned || a.updated_at != b.updated_at)
                };
                if changed { state_tick.borrow_mut().sessions = sessions; refresh_sessions(&state_tick, &list_tick); }
            }
            gtk::glib::ControlFlow::Continue
        });
    });
    // On-demand model service. Vega holds a lease while its window is open, so
    // the model is resident only when a front end that uses it is running.
    let lease_pid = std::process::id().to_string();
    let modelctl = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/bin/sirius-harness-modelctl"))
        .unwrap_or_else(|| PathBuf::from("sirius-harness-modelctl"));
    let stop_local_on_startup = {
        let st = state_lease.borrow();
        st.remote_enabled && st.remote.stop_local
    };
    {
        let modelctl = modelctl.clone();
        let pid = lease_pid.clone();
        let tx_lease = tx_ready.clone();
        std::thread::spawn(move || {
            if memory_profile_path().is_file() {
                let _ = write_memory_profile("", MemoryProfile::Default);
                if !stop_local_on_startup {
                    let _ = std::process::Command::new("systemctl")
                        .args(["--user", "restart", "llama-server"])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            }
            let outcome = std::process::Command::new(&modelctl)
                .args(["acquire", "--pid", &pid])
                .output();
            match outcome {
                Ok(output) if output.status.success() => {
                    if stop_local_on_startup {
                        let _ = std::process::Command::new(&modelctl)
                            .args(["stop"])
                            .output();
                    }
                    let name = serde_json::from_slice::<serde_json::Value>(&output.stdout)
                        .ok()
                        .and_then(|value| value.get("model").and_then(|model| model.as_str()).map(str::to_string))
                        .unwrap_or_default();
                    let _ = tx_lease.send(UiEvent::ModelReady(name));
                }
                Ok(output) => {
                    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    let _ = tx_lease.send(UiEvent::ModelFailed(if message.is_empty() { "llama-server did not start".to_string() } else { message }));
                }
                Err(error) => { let _ = tx_lease.send(UiEvent::ModelFailed(error.to_string())); }
            }
        });
    }
    {
        let modelctl = modelctl.clone();
        let pid = lease_pid;
        let profile_path = memory_profile_path();
        app.connect_shutdown(move |_| {
            let _ = std::fs::remove_file(&profile_path);
            let _ = std::process::Command::new(&modelctl)
                .args(["release", "--pid", &pid])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        });
    }
    app.run();
    Ok(())
}

#[cfg(test)]
mod shard_tests {
    use super::{is_later_shard, split_shard_index};
    use std::path::Path;

    #[test]
    fn reads_the_shard_index() {
        assert_eq!(split_shard_index("Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002"), Some(1));
        assert_eq!(split_shard_index("Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00002-of-00002"), Some(2));
        assert_eq!(split_shard_index("Llama-3-00003-of-00007"), Some(3));
    }

    #[test]
    fn ignores_names_that_are_not_shards() {
        // The n-gram table stores its shard number in metadata, not its name.
        assert_eq!(split_shard_index("Qwen4-35B-A3B-ngram-Q8_0"), None);
        assert_eq!(split_shard_index("Qwen4-35B-A3B-Cloudroom-2bit"), None);
        assert_eq!(split_shard_index("-00001-of-00002"), None);
        assert_eq!(split_shard_index("Model-0001-of-0002"), None);
        assert_eq!(split_shard_index("Model-00001-of-0002x"), None);
        assert_eq!(split_shard_index("Model-0000a-of-00002"), None);
    }

    #[test]
    fn only_shard_one_represents_the_model() {
        assert!(!is_later_shard(Path::new("/m/Model-00001-of-00002.gguf")));
        assert!(is_later_shard(Path::new("/m/Model-00002-of-00002.gguf")));
        assert!(is_later_shard(Path::new("/m/Model-00003-of-00007.gguf")));
        assert!(!is_later_shard(Path::new("/m/Model-2bit.gguf")));
        assert!(!is_later_shard(Path::new("/m/Model-00001-of-00002.GGUF")));
    }
}

#[cfg(test)]
mod permission_tests {
    use super::permission_policy;
    use harness_engine::tools::{PermissionEffect, ToolPolicy, ToolScopes};

    #[test]
    fn workspace_write_keeps_shell_but_blocks_host_mcp_and_plugins() {
        let mut scopes = ToolScopes::default();
        assert_eq!(
            permission_policy("workspace-write", false, &mut scopes),
            ToolPolicy::Full
        );
        assert!(scopes.permits("bash"));
        assert!(!scopes.permits("host_bash"));
        assert!(!scopes.permits("mcp__anything"));
        assert!(!scopes.permits("plugin__anything"));
    }

    #[test]
    fn accept_edits_asks_before_shell() {
        let mut scopes = ToolScopes::default();
        assert_eq!(
            permission_policy("accept-edits", false, &mut scopes),
            ToolPolicy::Full
        );
        assert!(scopes.permits("host_bash"));
        assert_eq!(
            scopes.decision("shell", "*"),
            Some(PermissionEffect::Ask)
        );
    }

    #[test]
    fn read_only_and_plan_mode_block_writes() {
        let mut scopes = ToolScopes::default();
        assert_eq!(
            permission_policy("read-only", false, &mut scopes),
            ToolPolicy::ReadOnly
        );
        assert_eq!(
            permission_policy("full-access", true, &mut scopes),
            ToolPolicy::ReadOnly
        );
    }

    #[test]
    fn full_access_adds_no_host_or_plugin_denials() {
        let mut scopes = ToolScopes::default();
        assert_eq!(
            permission_policy("full-access", false, &mut scopes),
            ToolPolicy::Full
        );
        assert!(scopes.permits("host_bash"));
        assert!(scopes.permits("plugin__anything"));
        assert!(scopes.permits("mcp__anything"));
    }
}

#[cfg(test)]
mod file_editor_tests {
    use super::{build_hunks, line_diff, reject_hunk_text, DiffKind};

    #[test]
    fn line_diff_marks_replacements() {
        let diff = line_diff("a\nb\nc", "a\nB\nc");
        let kinds: Vec<DiffKind> = diff.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            vec![DiffKind::Same, DiffKind::Del, DiffKind::Add, DiffKind::Same]
        );
        assert_eq!(diff[1].text, "b");
        assert_eq!(diff[2].text, "B");
    }

    #[test]
    fn hunks_can_be_rejected_for_replacements_deletions_and_insertions() {
        let replacement = build_hunks(&line_diff("a\nb\nc", "a\nB\nc"));
        assert_eq!(replacement.len(), 1);
        assert_eq!(replacement[0].before, "b");
        assert_eq!(replacement[0].after, "B");
        assert_eq!(reject_hunk_text("a\nB\nc", &replacement[0]), "a\nb\nc");

        let deletion = build_hunks(&line_diff("a\nb\nc", "a\nc"));
        assert_eq!(deletion[0].after, "");
        assert_eq!(deletion[0].after_start, 1);
        assert_eq!(deletion[0].after_line_count, 0);
        assert_eq!(reject_hunk_text("a\nc", &deletion[0]), "a\nb\nc");

        let insertion = build_hunks(&line_diff("a\nc", "a\nb\nc"));
        assert_eq!(insertion[0].after_start, 1);
        assert_eq!(insertion[0].after_line_count, 1);
        assert_eq!(reject_hunk_text("a\nb\nc", &insertion[0]), "a\nc");
    }

    #[test]
    fn separate_changes_become_separate_hunks() {
        let hunks = build_hunks(&line_diff("a\nb\nc\nd", "A\nb\nc\nD"));
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].before, "a");
        assert_eq!(hunks[0].after, "A");
        assert_eq!(hunks[1].before, "d");
        assert_eq!(hunks[1].after, "D");
    }
}

#[cfg(test)]
mod teamwork_tests {
    use super::delegation_limits;
    use harness_engine::agent::SessionTunables;

    #[test]
    fn teamwork_and_orchestrator_enable_subagents_but_plan_mode_disables_them() {
        let defaults = SessionTunables::chat();
        assert_eq!(delegation_limits(false, false, false, &defaults), (0, 0));
        assert_eq!(delegation_limits(false, true, false, &defaults), (2, 4));
        assert_eq!(delegation_limits(true, false, false, &defaults), (2, 4));
        assert_eq!(delegation_limits(true, true, true, &defaults), (0, 0));

        let mut custom = SessionTunables::chat();
        custom.max_depth = 5;
        custom.max_children = 8;
        assert_eq!(delegation_limits(false, true, false, &custom), (5, 8));
    }
}

#[cfg(test)]
mod export_tests {
    use super::format_session;
    use harness_engine::llm::Message;
    use harness_engine::session::Session;
    use std::path::PathBuf;
    use tokio::runtime::Runtime;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "vega-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn markdown_json_html_and_text_exports_contain_messages() {
        let data = temp_dir("exports");
        let runtime = Runtime::new().unwrap();
        let session = runtime.block_on(Session::create(&data, "deepseek-chat")).unwrap();
        runtime.block_on(session.append(serde_json::json!({
            "type": "message",
            "message": Message::user("hello from qa"),
        }))).unwrap();
        runtime.block_on(session.append(serde_json::json!({
            "type": "message",
            "message": Message::assistant("world from qa".into(), Vec::new()),
        }))).unwrap();
        let md = format_session(&runtime, &data, &session.id, "md").unwrap().1;
        let json = format_session(&runtime, &data, &session.id, "json").unwrap().1;
        let html = format_session(&runtime, &data, &session.id, "html").unwrap().1;
        let txt = format_session(&runtime, &data, &session.id, "txt").unwrap().1;
        assert!(md.contains("## You") && md.contains("hello from qa"));
        assert!(json.contains("\"messages\"") && json.contains("world from qa"));
        assert!(html.contains("<pre>hello from qa</pre>"));
        assert!(txt.contains("You:\nhello from qa"));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn html_export_escapes_message_content() {
        let data = temp_dir("html-escape");
        let runtime = Runtime::new().unwrap();
        let session = runtime.block_on(Session::create(&data, "deepseek-chat")).unwrap();
        runtime.block_on(session.append(serde_json::json!({
            "type": "message",
            "message": Message::user("a < b & c"),
        }))).unwrap();
        let html = format_session(&runtime, &data, &session.id, "html").unwrap().1;
        assert!(html.contains("a &lt; b &amp; c"));
        let _ = std::fs::remove_dir_all(data);
    }
}

#[cfg(test)]
mod session_search_tests {
    use super::search_session_messages;
    use harness_engine::llm::Message;
    use harness_engine::session::Session;
    use std::path::PathBuf;
    use tokio::runtime::Runtime;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "vega-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn searches_message_content_and_returns_a_snippet() {
        let data = temp_dir("session-search");
        let runtime = Runtime::new().unwrap();
        let matching = runtime.block_on(Session::create(&data, "deepseek-chat")).unwrap();
        runtime.block_on(matching.append(serde_json::json!({
            "type": "message",
            "message": Message::user("alpha NEEDLE omega"),
        }))).unwrap();
        let other = runtime.block_on(Session::create(&data, "deepseek-chat")).unwrap();
        runtime.block_on(other.append(serde_json::json!({
            "type": "message",
            "message": Message::user("unrelated text"),
        }))).unwrap();
        let hits = search_session_messages(&runtime, &data, "needle", "home");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, matching.id);
        assert!(hits[0].1.to_lowercase().contains("needle"));
        let _ = std::fs::remove_dir_all(data);
    }
}

#[cfg(test)]
mod prompt_template_tests {
    #[test]
    fn builtin_prompt_templates_are_available() {
        let templates = harness_engine::presets::list_prompt_templates().unwrap();
        let builtins = templates.iter().filter(|template| template.builtin).collect::<Vec<_>>();
        assert!(builtins.len() >= 3);
        assert!(builtins.iter().any(|template| template.content.contains("## Goal")));
        assert!(builtins.iter().any(|template| template.content.contains("prompt architect")));
        assert!(builtins.iter().any(|template| template.content.contains("Rough request")));
    }
}

#[cfg(test)]
mod agent_settings_tests {
    use super::load_agent_settings;
    use std::path::PathBuf;

    fn temp_file(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vega-{tag}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn web_research_defaults_off_and_loads_when_enabled() {
        let path = temp_file("agent-web");
        std::fs::write(&path, r#"{"effort":"high","permission":"workspace-write","teamwork":false}"#).unwrap();
        assert_eq!(load_agent_settings(&path).1, "lean");
        assert!(!load_agent_settings(&path).4);
        std::fs::write(&path, r#"{"effort":"off","tool_profile":"full","permission":"read-only","teamwork":true,"web_research":true,"documents":true}"#).unwrap();
        let (effort, tool_profile, permission, teamwork, web, documents) = load_agent_settings(&path);
        assert_eq!(effort, "off");
        assert_eq!(tool_profile, "full");
        assert_eq!(permission, "read-only");
        assert!(teamwork);
        assert!(web);
        assert!(documents);
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod work_settings_tests {
    use super::{load_work_settings, WorkDetail};

    fn temp_file(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "vega-{tag}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn tool_calls_default_off_and_load_when_enabled() {
        let path = temp_file("work-tools");
        std::fs::write(&path, r#"{"detail":"verbose"}"#).unwrap();
        let (detail, show_tool_calls, ..) = load_work_settings(&path);
        assert_eq!(detail, WorkDetail::Verbose);
        assert!(!show_tool_calls);
        std::fs::write(&path, r#"{"show_tool_calls":true}"#).unwrap();
        let (_, show_tool_calls, ..) = load_work_settings(&path);
        assert!(show_tool_calls);
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod approval_tests {
    use super::UiApprover;
    use harness_engine::approval::{ApprovalRequest, Approver};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn session_auto_approval_bypasses_the_ui() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = unbounded_channel();
        let approver = UiApprover {
            tx,
            auto: Arc::new(AtomicBool::new(true)),
        };
        let request = ApprovalRequest {
            name: "bash".to_string(),
            arguments: r#"{"command":"true"}"#.to_string(),
            reason: "shell: true".to_string(),
        };
        assert!(runtime.block_on(approver.approve(&request)));
        assert!(rx.try_recv().is_err(), "an auto-approved call must not reach the UI");
    }
}

#[cfg(test)]
mod theme_overlay_tests {
    use super::{bundled_theme, find_theme_directory_overlay_in};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "vega-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn bundled_overlays_cover_supported_themes() {
        for theme in [
            "Sweet",
            "Sweet-Ambar",
            "Sweet-Ambar-Blue",
            "Sweet-Ambar-Blue-Dark",
            "Sweet-Dark",
            "Sweet-mars",
            "Space-dark",
        ] {
            assert!(bundled_theme(theme, true).is_some(), "{theme} dark");
        }
        assert!(bundled_theme("Sweet", false).is_some());
        assert!(bundled_theme("Space-dark", false).is_some());
        assert!(bundled_theme("Not-A-Theme", true).is_none());
    }

    #[test]
    fn theme_directory_overlay_prefers_requested_mode() {
        let root = temp_dir("overlays");
        let overlay_dir = root.join("themes/Sweet-Test/libadwaita");
        std::fs::create_dir_all(&overlay_dir).unwrap();
        let dark = overlay_dir.join("dark.css");
        let light = overlay_dir.join("light.css");
        std::fs::write(&dark, "/* dark */").unwrap();
        std::fs::write(&light, "/* light */").unwrap();
        let theme_dirs = vec![root.join("themes")];

        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", true),
            Some(dark.clone())
        );
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(light)
        );
        std::fs::remove_file(overlay_dir.join("light.css")).unwrap();
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(dark)
        );
        assert!(find_theme_directory_overlay_in(&theme_dirs, "../Sweet-Test", false).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
