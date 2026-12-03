use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk4 as gtk;
use harness_engine::agent::{self, Config, EventSink};
use harness_engine::approval;
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::providers;
use harness_engine::registry::{self, Profile};
use harness_engine::session::Session;
use harness_engine::tools::{ToolPolicy, ToolScopes};
use libadwaita as adw;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

enum UiEvent {
    Session(String),
    Token(String),
    Done,
    Error(String),
}

struct Sink(UnboundedSender<UiEvent>);
impl EventSink for Sink {
    fn session(&mut self, id: &str) { let _ = self.0.send(UiEvent::Session(id.to_string())); }
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

struct ProfileEntry {
    name: String,
    profile: Profile,
}

struct AppState {
    runtime: Arc<Runtime>,
    home: PathBuf,
    workspace: PathBuf,
    data_dir: PathBuf,
    profiles: Vec<ProfileEntry>,
    current: usize,
    session: Option<String>,
    busy: bool,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<tokio::task::JoinHandle<()>>,
    tx: UnboundedSender<UiEvent>,
    rx: Option<UnboundedReceiver<UiEvent>>,
}

fn read_secret(home: &Path, name: &str) -> Option<String> {
    let path = home.join(".config/altair/secrets.env");
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (key, value) = line.split_once('=')?;
        if key.trim() == name {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() { return Some(value.to_string()); }
        }
    }
    None
}

fn profile_provider(profile: &Profile) -> providers::Spec {
    profile.provider.as_deref().and_then(providers::spec)
        .or_else(|| providers::PROVIDERS.iter().copied().find(|spec| spec.id != "local" && profile.endpoint.as_deref() == Some(spec.endpoint)))
        .unwrap_or(providers::PROVIDERS[1])
}

fn profile_key(home: &Path, profile: &Profile) -> Option<String> {
    let spec = profile_provider(profile);
    let name = profile.api_key_env.as_deref().or(spec.key_env)?;
    read_secret(home, name)
}

fn build_config(home: &Path, workspace: &Path, data_dir: &Path, profile: &Profile, cancel: Arc<AtomicBool>) -> anyhow::Result<Config> {
    let spec = profile_provider(profile);
    let endpoint = profile.endpoint.clone().unwrap_or_else(|| spec.endpoint.to_string());
    if endpoint.is_empty() { anyhow::bail!("profile has no endpoint"); }
    let api_key = profile_key(home, profile);
    if spec.key_env.is_some() && api_key.is_none() {
        anyhow::bail!("missing {} in ~/.config/altair/secrets.env", profile.api_key_env.as_deref().or(spec.key_env).unwrap_or("API key"));
    }
    let max_tokens = profile.max_tokens.unwrap_or(spec.max_tokens);
    let context_limit = profile.context_limit.unwrap_or(spec.context_limit);
    let policy = profile.tool_policy.as_deref().and_then(ToolPolicy::parse).unwrap_or(ToolPolicy::ReadOnly);
    Ok(Config {
        endpoint,
        model: profile.model.clone(),
        api_key,
        remote: true,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: 12,
        max_tokens,
        temperature: profile.temperature.unwrap_or(0.0),
        policy,
        plugins: Arc::new(Vec::new()),
        mcp: Arc::new(Vec::new()),
        scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
        approver: approval::auto(),
        dry_run: false,
        think: profile.think.unwrap_or(false),
        reasoning_effort: profile.reasoning_effort.clone(),
        disabled_skills: Vec::new(),
        disabled_plugins: Vec::new(),
        governor: Governor::new(ModelInfo { model: profile.model.clone(), n_ctx: context_limit, slots: 1 }, context_limit, max_tokens),
        cancel: Some(cancel),
        depth: 0,
        max_depth: profile.max_depth.unwrap_or(0),
        max_children: profile.max_children.unwrap_or(0),
        web: false,
        allow_downloads: false,
        hide_tool_result_get: true,
        automation_mode: false,
    })
}

fn load_profiles(home: &Path) -> Vec<ProfileEntry> {
    let path = home.join(".config/altair/models.json");
    let registry = registry::load(&path).ok().flatten().or_else(|| {
        serde_json::from_str(include_str!("../../altair/config/models.json")).ok()
    });
    let Some(registry) = registry else { return Vec::new(); };
    let mut entries: Vec<_> = registry.models.into_iter().map(|(name, profile)| ProfileEntry { name, profile }).collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let default = registry.default;
    if let Some(default) = default {
        if let Some(index) = entries.iter().position(|entry| entry.name == default) {
            entries.rotate_left(index);
        }
    }
    entries
}

fn append(view: &gtk::TextView, text: &str) {
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
}

fn main() -> anyhow::Result<()> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let workspace = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let data_dir = home.join(".local/share/altair-gtk");
    let profiles = load_profiles(&home);
    if profiles.is_empty() { anyhow::bail!("no Altair profiles found"); }
    let (tx, rx) = unbounded_channel();
    let state = Rc::new(RefCell::new(AppState {
        runtime: Arc::new(Runtime::new()?), home: home.clone(), workspace: workspace.clone(), data_dir: data_dir.clone(),
        profiles, current: 0, session: None, busy: false, cancel: None, task: None, tx, rx: Some(rx),
    }));

    let app = adw::Application::builder().application_id("org.siriusos.Altair.Gtk").build();
    app.connect_activate(move |app| {
        let window = adw::ApplicationWindow::builder().application(app).title("Altair GTK").default_width(1000).default_height(720).build();
        let header = adw::HeaderBar::new();
        let title = gtk::Label::new(Some("Altair GTK"));
        title.add_css_class("title-4");
        header.set_title_widget(Some(&title));
        let settings = gtk::Button::from_icon_name("emblem-system-symbolic");
        settings.set_tooltip_text(Some("Altair settings"));
        header.pack_end(&settings);

        let provider_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        provider_line.set_margin_top(8); provider_line.set_margin_bottom(8); provider_line.set_margin_start(12); provider_line.set_margin_end(12);
        let profile_combo = gtk::ComboBoxText::new();
        for entry in &state.borrow().profiles { profile_combo.append_text(&entry.name); }
        profile_combo.set_active(Some(0));
        let provider_label = gtk::Label::new(None); provider_label.add_css_class("dim-label");
        let key_label = gtk::Label::new(None); key_label.add_css_class("dim-label");
        provider_line.append(&gtk::Label::new(Some("Profile"))); provider_line.append(&profile_combo); provider_line.append(&provider_label); provider_line.append(&key_label);

        let chat = gtk::TextView::new();
        chat.set_editable(false); chat.set_cursor_visible(false); chat.set_wrap_mode(gtk::WrapMode::WordChar);
        chat.set_left_margin(16); chat.set_right_margin(16); chat.set_top_margin(12); chat.set_bottom_margin(12);
        let chat_scroll = gtk::ScrolledWindow::builder().child(&chat).vexpand(true).build();
        chat_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);

        let input = gtk::TextView::new();
        input.set_wrap_mode(gtk::WrapMode::WordChar);
        input.set_top_margin(8); input.set_bottom_margin(8); input.set_left_margin(8); input.set_right_margin(8);
        let input_scroll = gtk::ScrolledWindow::builder().child(&input).min_content_height(72).max_content_height(160).build();
        input_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        let send = gtk::Button::with_label("Send"); send.add_css_class("suggested-action");
        let stop = gtk::Button::with_label("Stop");
        let status = gtk::Label::new(Some("ready")); status.set_xalign(0.0); status.add_css_class("dim-label");
        let input_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        input_row.set_margin_top(6); input_row.set_margin_bottom(10); input_row.set_margin_start(12); input_row.set_margin_end(12);
        input_row.append(&input_scroll); input_row.append(&send); input_row.append(&stop);
        stop.set_sensitive(false);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&provider_line); body.append(&chat_scroll); body.append(&status); body.append(&input_row);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&body));
        window.set_content(Some(&toolbar));

        let refresh_labels = {
            let state = state.clone(); let provider_label = provider_label.clone(); let key_label = key_label.clone(); let send = send.clone();
            Rc::new(move || {
                let st = state.borrow();
                let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
                let spec = profile_provider(&entry.profile);
                provider_label.set_text(&format!("{} · {}", spec.label, entry.profile.model));
                key_label.set_text(if profile_key(&st.home, &entry.profile).is_some() { "key ready" } else { "key missing" });
                send.set_sensitive(!st.busy && profile_key(&st.home, &entry.profile).is_some());
            })
        };
        refresh_labels();

        let state_profile = state.clone(); let refresh_profile = refresh_labels.clone();
        profile_combo.connect_changed(move |combo| {
            if let Some(index) = combo.active() { state_profile.borrow_mut().current = index as usize; refresh_profile(); }
        });

        let state_settings = state.clone(); let window_settings = window.clone();
        settings.connect_clicked(move |_| {
            let st = state_settings.borrow();
            let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
            let spec = profile_provider(&entry.profile);
            let body = format!(
                "Profile: {}\nProvider: {}\nModel: {}\nEndpoint: {}\nSecrets: {}\n\nAdd DEEPSEEK_API_KEY or MOONSHOT_API_KEY to the secrets file, mode 600.",
                entry.name, spec.label, entry.profile.model,
                entry.profile.endpoint.as_deref().unwrap_or(spec.endpoint),
                st.home.join(".config/altair/secrets.env").display()
            );
            let dialog = adw::MessageDialog::new(Some(&window_settings), Some("Altair settings"), Some(&body));
            dialog.add_response("close", "Close");
            dialog.present();
        });

        send.connect_clicked({
            let state = state.clone(); let chat = chat.clone(); let input = input.clone(); let status = status.clone();
            let stop = stop.clone(); let send = send.clone(); let refresh = refresh_labels.clone();
            move |_| {
                let prompt = { let buffer = input.buffer(); buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string() };
                if prompt.trim().is_empty() { return; }
                let mut st = state.borrow_mut();
                if st.busy { return; }
                let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
                let cancel = Arc::new(AtomicBool::new(false));
                let config = match build_config(&st.home, &st.workspace, &st.data_dir, &entry.profile, cancel.clone()) {
                    Ok(config) => config,
                    Err(error) => { status.set_text(&format!("{error}")); return; }
                };
                let session_id = st.session.clone();
                let data_dir = st.data_dir.clone();
                st.busy = true; st.cancel = Some(cancel); status.set_text("sending…");
                append(&chat, &format!("You\n{prompt}\n\nAltair\n"));
                input.buffer().set_text("");
                send.set_sensitive(false); stop.set_sensitive(true);
                let (tx, rx) = unbounded_channel(); st.tx = tx.clone(); st.rx = Some(rx);
                let rt = st.runtime.clone();
                st.task = Some(rt.spawn(async move {
                    let (session, history) = if let Some(id) = session_id {
                        match Session::open(&data_dir, &id).await {
                            Ok(session) => match session.load_messages().await { Ok(history) => (session, history), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
                            Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                        }
                    } else {
                        match Session::create(&data_dir, &config.model).await {
                            Ok(session) => (session, Vec::new()),
                            Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                        }
                    };
                    let mut sink = Sink(tx.clone());
                    if let Err(error) = agent::run(config, &session, &prompt, history, &mut sink).await {
                        let _ = tx.send(UiEvent::Error(format!("{error:#}")));
                    }
                }));
                drop(st);
                let state_poll = state.clone(); let chat_poll = chat.clone(); let status_poll = status.clone();
                let stop_poll = stop.clone(); let refresh_poll = refresh.clone();
                gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
                    let mut st = state_poll.borrow_mut();
                    let mut events = Vec::new();
                    if let Some(rx) = &mut st.rx { while let Ok(event) = rx.try_recv() { events.push(event); } }
                    for event in events {
                        match event {
                            UiEvent::Session(id) => st.session = Some(id),
                            UiEvent::Token(text) => append(&chat_poll, &text),
                            UiEvent::Done => {
                                st.busy = false; st.cancel = None; st.task = None;
                                status_poll.set_text("ready");
                                stop_poll.set_sensitive(false);
                                drop(st);
                                refresh_poll();
                                return gtk::glib::ControlFlow::Break;
                            }
                            UiEvent::Error(error) => {
                                st.busy = false; st.cancel = None; st.task = None;
                                status_poll.set_text(&error);
                                append(&chat_poll, &format!("\nError: {error}\n"));
                                stop_poll.set_sensitive(false);
                                drop(st);
                                refresh_poll();
                                return gtk::glib::ControlFlow::Break;
                            }
                        }
                    }
                    gtk::glib::ControlFlow::Continue
                });
            }
        });

        stop.connect_clicked({
            let state = state.clone(); let status = status.clone(); let stop = stop.clone();
            move |_| {
                let mut st = state.borrow_mut();
                if let Some(cancel) = &st.cancel { cancel.store(true, Ordering::Relaxed); }
                if let Some(task) = st.task.take() { task.abort(); }
                st.busy = false; st.cancel = None;
                status.set_text("stopped");
                stop.set_sensitive(false);
            }
        });

        window.present();
    });
    app.run();
    Ok(())
}
