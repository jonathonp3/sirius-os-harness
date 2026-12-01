use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use eframe::egui;
use harness_engine::agent::{self, Config, EventSink};
use harness_engine::approval;
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::session::{self, Session};
use harness_engine::tools::{ToolPolicy, ToolScopes};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

enum UiEvent {
    Token(String),
    Reasoning(String),
    Tool(String),
    Done,
    Error(String),
}

struct UiSink(UnboundedSender<UiEvent>);
impl EventSink for UiSink {
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn reasoning(&mut self, text: &str) { let _ = self.0.send(UiEvent::Reasoning(text.to_string())); }
    fn tool_call(&mut self, name: &str, _args: &str) { let _ = self.0.send(UiEvent::Tool(name.to_string())); }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

#[derive(Clone)]
struct ChatMessage { role: String, text: String }

struct NativeApp {
    runtime: Arc<Runtime>,
    data_dir: PathBuf,
    workspace: PathBuf,
    endpoint: String,
    model: String,
    session: Option<String>,
    sessions: Vec<session::SessionSummary>,
    messages: Vec<ChatMessage>,
    prompt: String,
    status: String,
    busy: bool,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tx: UnboundedSender<UiEvent>,
}

impl NativeApp {
    fn new(rt: Arc<Runtime>) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let data_dir = home.join(".local/share/local-harness");
        let workspace = std::env::current_dir().unwrap_or_else(|_| home.clone());
        let endpoint = std::env::var("HARNESS_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:8080".to_string());
        let model = std::env::var("HARNESS_MODEL").unwrap_or_else(|_| "Qwen3.5-9B-Q4_K_M".to_string());
        let (tx, rx) = unbounded_channel();
        let mut app = Self {
            runtime: rt, data_dir, workspace, endpoint, model, session: None, sessions: Vec::new(),
            messages: Vec::new(), prompt: String::new(), status: "ready".to_string(), busy: false,
            rx: Some(rx), tx,
        };
        app.refresh_sessions();
        app
    }

    fn refresh_sessions(&mut self) {
        let data = self.data_dir.clone();
        let rt = self.runtime.clone();
        if let Ok((sessions, _)) = rt.block_on(session::list_sessions(&data)) {
            self.sessions = sessions;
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
        let rt = self.runtime.clone();
        rt.spawn(async move {
            let session = match session_id {
                Some(id) => Session::open(&data_dir, &id).await,
                None => Session::create(&data_dir, &model).await,
            };
            let session = match session {
                Ok(session) => session,
                Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
            };
            let info = ModelInfo { model: model.clone(), n_ctx: 16_384, slots: 1 };
            let config = Config {
                endpoint, model, api_key: None, remote: false, workspace, data_dir,
                max_steps: 12, max_tokens: 512, temperature: 0.0, policy: ToolPolicy::ReadOnly,
                plugins: Arc::new(Vec::new()), mcp: Arc::new(Vec::new()),
                scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
                approver: approval::deny(), dry_run: false, think: false,
                reasoning_effort: None, disabled_skills: Vec::new(), disabled_plugins: Vec::new(),
                governor: Governor::new(info, 16_384, 512), cancel: None, depth: 0,
                max_depth: 0, max_children: 0, web: false, allow_downloads: false,
                hide_tool_result_get: true, automation_mode: false,
            };
            let mut sink = UiSink(tx.clone());
            if let Err(error) = agent::run(config, &session, &text, Vec::new(), &mut sink).await {
                let _ = tx.send(UiEvent::Error(format!("{error:#}")));
            }
        });
        self.refresh_sessions();
    }
}

impl eframe::App for NativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(rx) = &mut self.rx {
            while let Ok(event) = rx.try_recv() {
                match event {
                    UiEvent::Token(text) => {
                        if let Some(last) = self.messages.last_mut() { last.text.push_str(&text); }
                    }
                    UiEvent::Reasoning(_) => {}
                    UiEvent::Tool(name) => self.status = format!("tool: {name}"),
                    UiEvent::Done => { self.busy = false; self.status = "ready".into(); }
                    UiEvent::Error(error) => { self.busy = false; self.status = error; }
                }
            }
        }
        egui::SidePanel::left("sessions").default_width(240.0).show(ctx, |ui| {
            ui.heading("Local Harness Native");
            ui.label(format!("model: {}", self.model));
            ui.separator();
            for item in self.sessions.iter().take(40) {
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
            if ui.button("New chat").clicked() {
                self.session = None;
                self.messages.clear();
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| { ui.label(&self.status); if self.busy { ui.spinner(); } });
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                for message in &self.messages {
                    ui.strong(&message.role);
                    ui.label(&message.text);
                    ui.separator();
                }
            });
            ui.separator();
            ui.add(egui::TextEdit::multiline(&mut self.prompt).desired_rows(3).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.busy, egui::Button::new("Send")).clicked() { self.send(); }
                if ui.button("Quit").clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            });
        });
        if self.busy { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    }
}

fn main() -> Result<()> {
    let rt = Arc::new(Runtime::new()?);
    let options = eframe::NativeOptions::default();
    eframe::run_native("Local Harness Native", options, Box::new(move |_cc| Box::new(NativeApp::new(rt.clone()))))
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}
