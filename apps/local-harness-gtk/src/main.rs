use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk4 as gtk;
use gtk::prelude::*;
use harness_engine::agent::{self, Config, EventSink};
use harness_engine::approval;
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolScopes};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

enum UiEvent { Token(String), Done, Error(String) }
struct Sink(UnboundedSender<UiEvent>);
impl EventSink for Sink {
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

struct AppState {
    runtime: Arc<Runtime>,
    data: PathBuf,
    workspace: PathBuf,
    endpoint: String,
    model: String,
    session: Option<String>,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tx: UnboundedSender<UiEvent>,
    busy: bool,
}

fn append(view: &gtk::TextView, text: &str) {
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
}

fn main() -> anyhow::Result<()> {
    let runtime = Arc::new(Runtime::new()?);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let workspace = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let (tx, rx) = unbounded_channel();
    let state = Rc::new(RefCell::new(AppState {
        runtime, data: home.join(".local/share/local-harness"), workspace,
        endpoint: std::env::var("HARNESS_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
        model: std::env::var("HARNESS_MODEL").unwrap_or_else(|_| "Qwen3.5-9B-Q4_K_M".into()),
        session: None, rx: Some(rx), tx, busy: false,
    }));

    let app = gtk::Application::builder().application_id("org.jonathonp3.LocalHarness.Gtk").build();
    app.connect_activate(move |app| {
        let window = gtk::ApplicationWindow::builder().application(app).title("Local Harness GTK").default_width(1000).default_height(700).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let header = gtk::HeaderBar::new();
        header.set_title_widget(Some(&gtk::Label::new(Some("Local Harness GTK"))));
        window.set_titlebar(Some(&header));

        let text = gtk::TextView::new();
        text.set_editable(false);
        text.set_monospace(true);
        let scroller = gtk::ScrolledWindow::builder().child(&text).vexpand(true).build();
        let entry = gtk::Entry::builder().placeholder_text("Ask the local model…").hexpand(true).build();
        let send = gtk::Button::with_label("Send");
        let status = gtk::Label::new(Some("ready"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&entry); row.append(&send);
        root.append(&scroller); root.append(&status); root.append(&row);
        window.set_child(Some(&root));

        let state_send = state.clone();
        let text_send = text.clone();
        let status_send = status.clone();
        let entry_send = entry.clone();
        send.connect_clicked(move |_| {
            let prompt = entry_send.text().to_string();
            if prompt.trim().is_empty() { return; }
            let mut st = state_send.borrow_mut();
            if st.busy { return; }
            entry_send.set_text("");
            st.busy = true;
            status_send.set_text("thinking…");
            append(&text_send, &format!("You:\n{prompt}\n\nAltair:\n"));
            let endpoint = st.endpoint.clone(); let model = st.model.clone(); let workspace = st.workspace.clone(); let data = st.data.clone();
            let session_id = st.session.clone();
            let (tx, rx) = unbounded_channel(); st.tx = tx.clone(); st.rx = Some(rx);
            let rt = st.runtime.clone();
            rt.spawn(async move {
                let session = match session_id { Some(id) => Session::open(&data, &id).await, None => Session::create(&data, &model).await };
                let session = match session { Ok(session) => session, Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } };
                let config = Config {
                    endpoint, model: model.clone(), api_key: None, remote: false, workspace, data_dir: data,
                    max_steps: 12, max_tokens: 512, temperature: 0.0, policy: ToolPolicy::ReadOnly,
                    plugins: Arc::new(Vec::new()), mcp: Arc::new(Vec::new()), scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
                    approver: approval::auto(), dry_run: false, think: false, reasoning_effort: None,
                    disabled_skills: Vec::new(), disabled_plugins: Vec::new(),
                    governor: Governor::new(ModelInfo { model, n_ctx: 16_384, slots: 1 }, 16_384, 512),
                    cancel: None, depth: 0, max_depth: 0, max_children: 0, web: false, allow_downloads: false,
                    hide_tool_result_get: true, automation_mode: false,
                };
                let mut sink = Sink(tx.clone());
                if let Err(error) = agent::run(config, &session, &prompt, Vec::new(), &mut sink).await {
                    let _ = tx.send(UiEvent::Error(format!("{error:#}")));
                }
            });
        });

        let state_poll = state.clone();
        let text_poll = text.clone();
        let status_poll = status.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            let mut st = state_poll.borrow_mut();
            let mut events = Vec::new();
            if let Some(rx) = &mut st.rx {
                while let Ok(event) = rx.try_recv() { events.push(event); }
            }
            for event in events {
                match event {
                    UiEvent::Token(text) => append(&text_poll, &text),
                    UiEvent::Done => { st.busy = false; status_poll.set_text("ready"); }
                    UiEvent::Error(error) => { st.busy = false; status_poll.set_text(&error); append(&text_poll, &format!("\nError: {error}\n")); }
                }
            }
            gtk::glib::ControlFlow::Continue
        });
        window.present();
    });
    app.run();
    Ok(())
}
