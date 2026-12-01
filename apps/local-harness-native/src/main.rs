use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use eframe::egui;
use harness_engine::agent::{self, Config, EventSink};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::registry;
use harness_engine::session::{self, Session};
use harness_engine::mcp::{self, McpFailure, McpServer};
use harness_engine::automations::{self, AutomationTask};
use harness_engine::tools::{ToolPolicy, ToolScopes};
use harness_engine::workspaces::{self, Workspace};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

enum UiEvent {
    Token(String),
    Reasoning(String),
    ToolCall { name: String, arguments: String },
    ToolResult(String),
    Approval { request: ApprovalRequest, responder: oneshot::Sender<bool> },
    Done,
    Error(String),
}

struct UiSink(UnboundedSender<UiEvent>);
impl EventSink for UiSink {
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn reasoning(&mut self, text: &str) { let _ = self.0.send(UiEvent::Reasoning(text.to_string())); }
    fn tool_call(&mut self, name: &str, arguments: &str) { let _ = self.0.send(UiEvent::ToolCall { name: name.to_string(), arguments: arguments.to_string() }); }
    fn tool_result(&mut self, result: &str) { let _ = self.0.send(UiEvent::ToolResult(result.to_string())); }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

struct UiApprover(UnboundedSender<UiEvent>);
#[async_trait]
impl Approver for UiApprover {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        let (responder, receiver) = oneshot::channel();
        if self.0.send(UiEvent::Approval { request: request.clone(), responder }).is_err() {
            return false;
        }
        receiver.await.unwrap_or(false)
    }
}

#[derive(Clone)]
struct ChatMessage { role: String, text: String }

#[derive(Clone)]
struct ToolCard { name: String, arguments: String, result: String }

struct NativeApp {
    runtime: Arc<Runtime>,
    data_dir: PathBuf,
    workspace: PathBuf,
    workspace_id: String,
    workspaces: Vec<Workspace>,
    endpoint: String,
    model: String,
    profiles: Vec<String>,
    selected_profile: String,
    session: Option<String>,
    sessions: Vec<session::SessionSummary>,
    messages: Vec<ChatMessage>,
    tools: Vec<ToolCard>,
    prompt: String,
    status: String,
    busy: bool,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tx: UnboundedSender<UiEvent>,
    pending_approval: Option<(ApprovalRequest, oneshot::Sender<bool>)>,
    mcp_servers: Arc<Vec<Arc<McpServer>>>,
    mcp_failures: Vec<McpFailure>,
    tasks: Vec<AutomationTask>,
    mcp_open: bool,
    tasks_open: bool,
    files_open: bool,
    file_dir: PathBuf,
    file_entries: Vec<(String, PathBuf, bool)>,
    file_text: String,
    file_image: Option<egui::TextureHandle>,
}

impl NativeApp {
    fn new(rt: Arc<Runtime>) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let data_dir = home.join(".local/share/local-harness");
        let base = std::env::current_dir().unwrap_or_else(|_| home.clone());
        let workspace_list = rt.block_on(workspaces::list(&data_dir, &base)).unwrap_or_default();
        let home_ws = workspaces::home_workspace(&base);
        let (workspace_id, workspace) = workspace_list.iter()
            .find(|item| item.id == home_ws.id)
            .map(|item| (item.id.clone(), PathBuf::from(&item.path)))
            .unwrap_or((home_ws.id, PathBuf::from(&home_ws.path)));
        let mut endpoint = std::env::var("HARNESS_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:8080".to_string());
        let mut model = std::env::var("HARNESS_MODEL").unwrap_or_else(|_| "Qwen3.5-9B-Q4_K_M".to_string());
        let mut profiles = Vec::new();
        let mut selected_profile = String::new();
        if let Ok(path) = registry::default_path() {
            if let Ok(Some(reg)) = registry::load(&path) {
                profiles.extend(reg.models.keys().cloned());
                selected_profile = reg.default.clone().or_else(|| profiles.first().cloned()).unwrap_or_default();
                if let Some(profile) = reg.models.get(&selected_profile) {
                    model = profile.model.clone();
                    if let Some(value) = &profile.endpoint { endpoint = value.clone(); }
                }
            }
        }
        let mcp_path = home.join(".harness/mcp.json");
        let loaded_mcp = if mcp_path.is_file() { rt.block_on(mcp::load(&mcp_path)).ok() } else { None };
        let (mcp_servers, mcp_failures) = match loaded_mcp {
            Some(load) => (Arc::new(load.servers), load.failures),
            None => (Arc::new(Vec::new()), Vec::new()),
        };
        let tasks = rt.block_on(automations::load(&data_dir.join("automations.json"))).unwrap_or_default();
        let (tx, rx) = unbounded_channel();
        let mut app = Self {
            runtime: rt, data_dir, workspace: workspace.clone(), workspace_id, workspaces: workspace_list, endpoint, model,
            profiles, selected_profile, session: None, sessions: Vec::new(), messages: Vec::new(), tools: Vec::new(),
            prompt: String::new(), status: "ready".to_string(), busy: false, rx: Some(rx), tx,
            pending_approval: None, mcp_servers, mcp_failures, tasks, mcp_open: false, tasks_open: false,
            files_open: false, file_dir: workspace.clone(), file_entries: Vec::new(), file_text: String::new(), file_image: None,
        };
        app.refresh_sessions();
        app
    }

    fn refresh_sessions(&mut self) {
        let data = self.data_dir.clone();
        if let Ok((sessions, _)) = self.runtime.block_on(session::list_sessions(&data)) {
            self.sessions = sessions;
        }
    }

    fn choose_profile(&mut self, name: &str) {
        self.selected_profile = name.to_string();
        if let Ok(path) = registry::default_path() {
            if let Ok(Some(reg)) = registry::load(&path) {
                if let Some(profile) = reg.models.get(name) {
                    self.model = profile.model.clone();
                    if let Some(endpoint) = &profile.endpoint { self.endpoint = endpoint.clone(); }
                }
            }
        }
    }

    fn refresh_files(&mut self) {
        self.file_entries.clear();
        if let Ok(entries) = std::fs::read_dir(&self.file_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') { continue; }
                let is_dir = path.is_dir();
                self.file_entries.push((name, path, is_dir));
            }
            self.file_entries.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        }
    }

    fn open_file(&mut self, path: &std::path::Path, ctx: &egui::Context) {
        self.file_image = None;
        self.file_text.clear();
        let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
        if ["png", "jpg", "jpeg", "gif", "webp"].contains(&ext.as_str()) {
            if let Ok(image) = image::open(path) {
                let rgba = image.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                self.file_image = Some(ctx.load_texture(path.file_name().unwrap_or_default().to_string_lossy(), color, Default::default()));
            }
        } else if let Ok(text) = std::fs::read_to_string(path) {
            self.file_text = text;
        }
    }

    fn send(&mut self) {
        let text = self.prompt.trim().to_string();
        if text.is_empty() || self.busy { return; }
        self.prompt.clear();
        self.messages.push(ChatMessage { role: "user".into(), text: text.clone() });
        self.messages.push(ChatMessage { role: "assistant".into(), text: String::new() });
        self.busy = true;
        self.status = "thinking".into();
        let (tx, rx) = unbounded_channel();
        self.tx = tx.clone();
        self.rx = Some(rx);
        let endpoint = self.endpoint.clone();
        let model = self.model.clone();
        let workspace = self.workspace.clone();
        let data_dir = self.data_dir.clone();
        let session_id = self.session.clone();
        let mcp_servers = self.mcp_servers.clone();
        let rt = self.runtime.clone();
        rt.spawn(async move {
            let (session, history) = match session_id {
                Some(id) => match Session::open(&data_dir, &id).await {
                    Ok(session) => match session.load_messages().await {
                        Ok(history) => (session, history),
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    },
                    Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                },
                None => match Session::create(&data_dir, &model).await {
                    Ok(session) => (session, Vec::new()),
                    Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                },
            };
            let info = ModelInfo { model: model.clone(), n_ctx: 16_384, slots: 1 };
            let config = Config {
                endpoint, model, api_key: None, remote: false, workspace, data_dir,
                max_steps: 12, max_tokens: 512, temperature: 0.0, policy: ToolPolicy::Full,
                plugins: Arc::new(Vec::new()), mcp: mcp_servers,
                scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
                approver: Arc::new(UiApprover(tx.clone())), dry_run: false, think: false,
                reasoning_effort: None, disabled_skills: Vec::new(), disabled_plugins: Vec::new(),
                governor: Governor::new(info, 16_384, 512), cancel: None, depth: 0,
                max_depth: 0, max_children: 0, web: false, allow_downloads: false,
                hide_tool_result_get: true, automation_mode: false,
            };
            let mut sink = UiSink(tx.clone());
            if let Err(error) = agent::run(config, &session, &text, history, &mut sink).await {
                let _ = tx.send(UiEvent::Error(format!("{error:#}")));
            }
        });
        self.refresh_sessions();
    }
}

fn markdown_ui(ui: &mut egui::Ui, text: &str) {
    let mut code = false;
    for line in text.lines() {
        if line.starts_with("```") { code = !code; continue; }
        if code { ui.monospace(line); continue; }
        if let Some(heading) = line.strip_prefix("### ") { ui.heading(heading); }
        else if let Some(heading) = line.strip_prefix("## ") { ui.heading(heading); }
        else if let Some(heading) = line.strip_prefix("# ") { ui.heading(heading); }
        else if line.starts_with("- ") || line.starts_with("* ") { ui.label(format!("• {}", &line[2..])); }
        else if line.is_empty() { ui.add_space(4.0); }
        else { ui.label(line); }
    }
}

impl eframe::App for NativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(rx) = &mut self.rx {
            while let Ok(event) = rx.try_recv() {
                match event {
                    UiEvent::Token(text) => { if let Some(last) = self.messages.last_mut() { last.text.push_str(&text); } }
                    UiEvent::Reasoning(_) => {}
                    UiEvent::ToolCall { name, arguments } => {
                        self.status = format!("tool: {name}");
                        self.tools.push(ToolCard { name, arguments, result: String::new() });
                    }
                    UiEvent::ToolResult(result) => { if let Some(card) = self.tools.last_mut() { card.result = result; } }
                    UiEvent::Approval { request, responder } => self.pending_approval = Some((request, responder)),
                    UiEvent::Done => { self.busy = false; self.status = "ready".into(); }
                    UiEvent::Error(error) => { self.busy = false; self.status = error; }
                }
            }
        }

        if let Some((request, _)) = &self.pending_approval {
            let mut decision = None;
            egui::Window::new("Approval required").collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label(&request.reason);
                ui.code(format!("{} {}", request.name, request.arguments));
                ui.horizontal(|ui| {
                    if ui.button("Approve").clicked() { decision = Some(true); }
                    if ui.button("Deny").clicked() { decision = Some(false); }
                });
            });
            if let Some(value) = decision {
                if let Some((_, responder)) = self.pending_approval.take() { let _ = responder.send(value); }
            }
        }

        egui::SidePanel::left("sessions").default_width(250.0).show(ctx, |ui| {
            ui.heading("Local Harness Native");
            ui.label(format!("model: {}", self.model));
            let workspace_list = self.workspaces.clone();
            let mut chosen_workspace = None;
            egui::ComboBox::from_label("Workspace")
                .selected_text(workspace_list.iter().find(|item| item.id == self.workspace_id).map(|item| item.name.clone()).unwrap_or_else(|| "Home".into()))
                .show_ui(ui, |ui| {
                    for item in &workspace_list {
                        if ui.selectable_label(self.workspace_id == item.id, &item.name).clicked() {
                            chosen_workspace = Some((item.id.clone(), item.path.clone()));
                        }
                    }
                });
            if let Some((id, path)) = chosen_workspace {
                self.workspace_id = id;
                self.workspace = PathBuf::from(path);
                self.session = None;
                self.messages.clear();
            }
            let profile_list = self.profiles.clone();
            let mut chosen_profile = None;
            egui::ComboBox::from_label("Profile")
                .selected_text(if self.selected_profile.is_empty() { "local" } else { &self.selected_profile })
                .show_ui(ui, |ui| {
                    for name in &profile_list {
                        if ui.selectable_label(&self.selected_profile == name, name).clicked() { chosen_profile = Some(name.clone()); }
                    }
                });
            if let Some(name) = chosen_profile { self.choose_profile(&name); }
            ui.separator();
            let session_list: Vec<_> = self.sessions.iter().filter(|item| item.workspace == self.workspace_id).take(40).cloned().collect();
            for item in &session_list {
                if ui.selectable_label(self.session.as_deref() == Some(&item.id), &item.title).clicked() {
                    self.session = Some(item.id.clone());
                    self.messages.clear();
                    if let Ok(session) = self.runtime.block_on(Session::open(&self.data_dir, &item.id)) {
                        if let Ok(history) = self.runtime.block_on(session.load_messages()) {
                            for message in history {
                                if message.role != "system" {
                                    self.messages.push(ChatMessage { role: message.role, text: message.content.unwrap_or_default() });
                                }
                            }
                        }
                    }
                }
            }
            ui.separator();
            if ui.button("New chat").clicked() { self.session = None; self.messages.clear(); }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
                if self.busy { ui.spinner(); }
                if ui.button("MCP").clicked() { self.mcp_open = true; }
                if ui.button("Tasks").clicked() { self.tasks_open = true; }
                if ui.button("Files").clicked() {
                    self.files_open = true;
                    self.file_dir = self.workspace.clone();
                    self.refresh_files();
                }
            });
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                for message in &self.messages {
                    ui.strong(&message.role);
                    if message.role == "assistant" { markdown_ui(ui, &message.text); } else { ui.monospace(&message.text); }
                    ui.separator();
                }
                for card in &self.tools {
                    ui.collapsing(format!("Tool: {}", card.name), |ui| {
                        ui.monospace(&card.arguments);
                        if !card.result.is_empty() { ui.separator(); ui.monospace(&card.result); }
                    });
                }
            });
            ui.separator();
            ui.add(egui::TextEdit::multiline(&mut self.prompt).desired_rows(3).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.busy, egui::Button::new("Send")).clicked() { self.send(); }
                if ui.button("Quit").clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            });
        });
        let mut mcp_open = self.mcp_open;
        egui::Window::new("MCP").open(&mut mcp_open).show(ctx, |ui| {
            for server in self.mcp_servers.iter() {
                ui.collapsing(&server.name, |ui| {
                    ui.label(server.transport_name());
                    for tool in &server.tools { ui.label(format!("{} — {}", tool.call_name, tool.description)); }
                });
            }
            for failure in &self.mcp_failures { ui.colored_label(egui::Color32::RED, format!("{}: {}", failure.name, failure.error)); }
            if self.mcp_servers.is_empty() && self.mcp_failures.is_empty() { ui.label("No MCP servers configured."); }
        });
        self.mcp_open = mcp_open;

        let mut tasks_open = self.tasks_open;
        egui::Window::new("Tasks").open(&mut tasks_open).show(ctx, |ui| {
            if self.tasks.is_empty() { ui.label("No automation tasks."); }
            for task in &self.tasks {
                ui.group(|ui| {
                    ui.strong(&task.title);
                    ui.label(format!("{} at {}", task.frequency, task.time));
                    if task.ended { ui.label("ended"); } else if task.paused { ui.label("paused"); } else { ui.label("active"); }
                    if let Some(result) = &task.last_result { ui.label(result); }
                });
            }
        });
        self.tasks_open = tasks_open;

        let mut files_open = self.files_open;
        let mut file_action: Option<(PathBuf, bool)> = None;
        egui::Window::new("Files").open(&mut files_open).default_size([720.0, 520.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Up").clicked() { if let Some(parent) = self.file_dir.parent() { file_action = Some((parent.to_path_buf(), true)); } }
                ui.label(self.file_dir.display().to_string());
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (name, path, is_dir) in &self.file_entries {
                    let label = if *is_dir { format!("▸ {name}") } else { name.clone() };
                    if ui.button(label).clicked() { file_action = Some((path.clone(), *is_dir)); }
                }
            });
            ui.separator();
            if let Some(texture) = &self.file_image {
                let size = texture.size_vec2();
                ui.image((texture.id(), size));
            } else if !self.file_text.is_empty() {
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| { ui.monospace(&self.file_text); });
            }
        });
        self.files_open = files_open;
        if let Some((path, is_dir)) = file_action {
            if is_dir { self.file_dir = path; self.refresh_files(); }
            else { self.open_file(&path, ctx); }
        }
        if self.busy { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    }
}

fn main() -> Result<()> {
    let rt = Arc::new(Runtime::new()?);
    let options = eframe::NativeOptions::default();
    eframe::run_native("Local Harness Native", options, Box::new(move |_cc| Box::new(NativeApp::new(rt.clone()))))
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}
