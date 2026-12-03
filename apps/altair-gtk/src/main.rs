use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk4 as gtk;
use base64::Engine;
use harness_engine::agent::{run_with_images, Config, EventSink};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::plugins::{self, Plugin};
use harness_engine::providers;
use harness_engine::registry::{self, Profile};
use harness_engine::feedback::{self, FeedbackEntry};
use harness_engine::session::{self, Session, SessionIndex, SessionMeta, SessionSummary};
use harness_engine::tools::{ToolPolicy, ToolScopes};
use harness_engine::workspaces::{self, Workspace};
use libadwaita as adw;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

enum UiEvent {
    Session(String),
    Token(String),
    Reasoning(String),
    ToolCall { name: String, arguments: String },
    ToolResult(String),
    Approval { request: ApprovalRequest, responder: oneshot::Sender<bool> },
    Done,
    Error(String),
}

struct Sink(UnboundedSender<UiEvent>);
impl EventSink for Sink {
    fn session(&mut self, id: &str) { let _ = self.0.send(UiEvent::Session(id.to_string())); }
    fn token(&mut self, text: &str) { let _ = self.0.send(UiEvent::Token(text.to_string())); }
    fn reasoning(&mut self, text: &str) { let _ = self.0.send(UiEvent::Reasoning(text.to_string())); }
    fn tool_call(&mut self, name: &str, arguments: &str) { let _ = self.0.send(UiEvent::ToolCall { name: name.to_string(), arguments: arguments.to_string() }); }
    fn tool_result(&mut self, result: &str) { let _ = self.0.send(UiEvent::ToolResult(result.to_string())); }
    fn finish(&mut self) { let _ = self.0.send(UiEvent::Done); }
}

struct UiApprover(UnboundedSender<UiEvent>);
#[async_trait::async_trait]
impl Approver for UiApprover {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        let (responder, receiver) = oneshot::channel();
        if self.0.send(UiEvent::Approval { request: request.clone(), responder }).is_err() { return false; }
        receiver.await.unwrap_or(false)
    }
}

struct ProfileEntry {
    name: String,
    profile: Profile,
}

fn file_diff_stats(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") { continue; }
        if line.starts_with('+') { added += 1; }
        else if line.starts_with('-') { removed += 1; }
    }
    (added, removed)
}

struct FileCard {
    stats: gtk::Label,
    path: String,
}

struct ToolRow {
    args: gtk::Label,
    result: gtk::Label,
    file: Option<FileCard>,
}

struct AppState {
    runtime: Arc<Runtime>,
    home: PathBuf,
    base: PathBuf,
    data_dir: PathBuf,
    profiles: Vec<ProfileEntry>,
    current: usize,
    workspaces: Vec<Workspace>,
    workspace_id: String,
    workspace: PathBuf,
    sessions: Vec<SessionSummary>,
    session: Option<String>,
    search: String,
    busy: bool,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<tokio::task::JoinHandle<()>>,
    tx: UnboundedSender<UiEvent>,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tool_rows: Vec<ToolRow>,
    tool_names: Vec<String>,
    reasoning_row: Option<(gtk::Expander, gtk::Label)>,
    response_start: Option<gtk::TextMark>,
    approval_session: bool,
    attachments: Vec<(String, String)>,
    images: Vec<(String, String)>,
    selected: HashSet<String>,
    mcp_servers: Arc<Vec<Arc<harness_engine::mcp::McpServer>>>,
    mcp_failures: Vec<harness_engine::mcp::McpFailure>,
    plugins: Arc<Vec<Plugin>>,
    skills: Vec<(String, String)>,
    disabled_skills: HashSet<String>,
    disabled_plugins: HashSet<String>,
    reasoning_override: Option<String>,
    policy_override: Option<ToolPolicy>,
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

fn build_config(home: &Path, workspace: &Path, data_dir: &Path, profile: &Profile, cancel: Arc<AtomicBool>, approver: Arc<dyn Approver>, mcp: Arc<Vec<Arc<harness_engine::mcp::McpServer>>>, plugins: Arc<Vec<Plugin>>, disabled_skills: &[String], disabled_plugins: &[String], policy_override: Option<ToolPolicy>, reasoning_override: Option<&str>) -> anyhow::Result<Config> {
    let spec = profile_provider(profile);
    let endpoint = profile.endpoint.clone().unwrap_or_else(|| spec.endpoint.to_string());
    if endpoint.is_empty() { anyhow::bail!("profile has no endpoint"); }
    let api_key = profile_key(home, profile);
    if spec.key_env.is_some() && api_key.is_none() {
        anyhow::bail!("missing {} in ~/.config/altair/secrets.env", profile.api_key_env.as_deref().or(spec.key_env).unwrap_or("API key"));
    }
    let max_tokens = profile.max_tokens.unwrap_or(spec.max_tokens);
    let context_limit = profile.context_limit.unwrap_or(spec.context_limit);
    let policy = policy_override.or_else(|| profile.tool_policy.as_deref().and_then(ToolPolicy::parse)).unwrap_or(ToolPolicy::ReadOnly);
    Ok(Config {
        endpoint,
        model: profile.model.clone(),
        api_key,
        remote: true,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: 12,
        max_tokens,
        temperature: if spec.id == "kimi" { 1.0 } else { profile.temperature.unwrap_or(0.0) },
        policy,
        plugins,
        mcp,
        scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
        approver,
        dry_run: false,
        think: profile.think.unwrap_or(false),
        reasoning_effort: reasoning_override.map(str::to_string).or_else(|| profile.reasoning_effort.clone()),
        disabled_skills: disabled_skills.to_vec(),
        disabled_plugins: disabled_plugins.to_vec(),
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
    let registry = registry::load(&path).ok().flatten().or_else(|| serde_json::from_str(include_str!("../../altair/config/models.json")).ok());
    let Some(registry) = registry else { return Vec::new(); };
    let default = registry.default.clone();
    let mut entries: Vec<_> = registry.models.into_iter().map(|(name, profile)| ProfileEntry { name, profile }).collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(default) = default {
        if let Some(index) = entries.iter().position(|entry| entry.name == default) { entries.rotate_left(index); }
    }
    entries
}

fn ensure_chat_tags(buffer: &gtk::TextBuffer) {
    if buffer.tag_table().lookup("role").is_some() { return; }
    buffer.create_tag(Some("role"), &[("weight", &700i32), ("foreground", &"#6b6b6b"), ("pixels-above-lines", &8i32)]);
    buffer.create_tag(Some("user-body"), &[("paragraph-background", &"#EEF2F7"), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
    buffer.create_tag(Some("assistant-body"), &[("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
    buffer.create_tag(Some("md-h1"), &[("weight", &800i32), ("scale", &1.6f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &10i32)]);
    buffer.create_tag(Some("md-h2"), &[("weight", &700i32), ("scale", &1.35f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &8i32)]);
    buffer.create_tag(Some("md-h3"), &[("weight", &700i32), ("scale", &1.15f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &6i32)]);
    buffer.create_tag(Some("md-bold"), &[("weight", &700i32)]);
    buffer.create_tag(Some("md-code"), &[("family", &"monospace"), ("foreground", &"#005cc5"), ("background", &"#f3f3f3")]);
    buffer.create_tag(Some("md-inline-code"), &[("family", &"monospace"), ("foreground", &"#1f6f95"), ("background", &"#e8eef8")]);
    buffer.create_tag(Some("md-link"), &[("foreground", &"#0969da"), ("underline", &gtk::pango::Underline::Single)]);
}

fn append_role(view: &gtk::TextView, role: &str) {
    ensure_chat_tags(&view.buffer());
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, &format!("\n{role}\n"), &["role"]);
}

fn append_tagged(view: &gtk::TextView, text: &str, tag: &str) {
    ensure_chat_tags(&view.buffer());
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, text, &[tag]);
}

fn append(view: &gtk::TextView, text: &str) {
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
}

fn append_inline(buffer: &gtk::TextBuffer, text: &str) {
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(start) = rest.find("**") {
            if let Some(end) = rest[start + 2..].find("**") {
                if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, &rest[start + 2..start + 2 + end], &["md-bold"]);
                rest = &rest[start + 2 + end + 2..];
                continue;
            }
        }
        if let Some(start) = rest.find('`') {
            if let Some(end) = rest[start + 1..].find('`') {
                if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, &rest[start + 1..start + 1 + end], &["md-inline-code"]);
                rest = &rest[start + 1 + end + 1..];
                continue;
            }
        }
        let mut iter = buffer.end_iter();
        buffer.insert(&mut iter, rest);
        break;
    }
}

fn append_markdown(view: &gtk::TextView, text: &str) {
    ensure_chat_tags(&view.buffer());
    let buffer = view.buffer();
    let mut in_code = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") { in_code = !in_code; continue; }
        if in_code {
            let mut iter = buffer.end_iter();
            buffer.insert_with_tags_by_name(&mut iter, &format!("{line}\n"), &["md-code"]);
            continue;
        }
        let (tag, content) = if let Some(value) = trimmed.strip_prefix("### ") { (Some("md-h3"), value) }
            else if let Some(value) = trimmed.strip_prefix("## ") { (Some("md-h2"), value) }
            else if let Some(value) = trimmed.strip_prefix("# ") { (Some("md-h1"), value) }
            else { (None, line) };
        if let Some(tag) = tag {
            let mut iter = buffer.end_iter();
            buffer.insert_with_tags_by_name(&mut iter, &format!("{content}\n"), &[tag]);
        } else {
            append_inline(&buffer, content);
            let mut end = buffer.end_iter();
            buffer.insert(&mut end, "\n");
        }
    }
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, "");
}

fn render_markdown_response(view: &gtk::TextView, mark: &gtk::TextMark) {
    let buffer = view.buffer();
    let mut start = buffer.iter_at_mark(mark);
    let mut end = buffer.end_iter();
    if start < end {
        let text = buffer.text(&start, &end, false).to_string();
        buffer.delete(&mut start, &mut end);
        let body_mark = buffer.create_mark(None, &start, true);
        append_markdown(view, &text);
        let body_start = buffer.iter_at_mark(&body_mark);
        let body_end = buffer.end_iter();
        buffer.apply_tag_by_name("assistant-body", &body_start, &body_end);
        buffer.delete_mark(&body_mark);
    }
    buffer.delete_mark(mark);
}

fn prompt_text<F: FnOnce(String) + 'static>(parent: &impl IsA<gtk::Window>, title: &str, initial: &str, callback: F) {
    let dialog = adw::MessageDialog::new(Some(parent), Some(title), None);
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_activates_default(true);
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("ok", "OK");
    dialog.set_default_response(Some("ok"));
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let entry_value = entry.clone();
    let callback = Rc::new(RefCell::new(Some(callback)));
    let callback_click = callback.clone();
    dialog.connect_response(None, move |dialog, response| {
        if response == "ok" {
            if let Some(callback) = callback_click.borrow_mut().take() {
                callback(entry_value.text().to_string());
            }
        }
        dialog.close();
    });
    dialog.present();
}

fn update_session_meta(runtime: &Runtime, data: &Path, id: &str, title: Option<String>, pinned: Option<bool>) {
    let mut index = runtime.block_on(SessionIndex::load(data)).unwrap_or_default();
    let meta = index.sessions.entry(id.to_string()).or_insert_with(SessionMeta::default);
    if let Some(title) = title { meta.title = Some(title); }
    if let Some(pinned) = pinned { meta.pinned = pinned; }
    let _ = runtime.block_on(index.save(data));
}

fn add_message_actions(
    view: &gtk::TextView,
    window: &impl IsA<gtk::Window>,
    session: &str,
    message_index: usize,
    content: &str,
    state: &Rc<RefCell<AppState>>,
    list: &gtk::ListBox,
    status: &gtk::Label,
) {
    if session.is_empty() || content.trim().is_empty() { return; }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.set_margin_start(16); row.set_margin_end(16); row.set_margin_top(2); row.set_margin_bottom(8);
    let copy = gtk::Button::from_icon_name("edit-copy-symbolic"); copy.add_css_class("flat"); copy.set_tooltip_text(Some("Copy response"));
    let text_copy = content.to_string();
    copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&text_copy); } });
    row.append(&copy);
    let message_id = format!("{session}:{message_index}");
    let up = gtk::Button::with_label("👍"); up.add_css_class("flat"); up.set_tooltip_text(Some("Good response"));
    let state_up = state.clone(); let status_up = status.clone(); let session_up = session.to_string(); let id_up = message_id.clone();
    up.connect_clicked(move |button| {
        let data = state_up.borrow().data_dir.clone();
        let _ = feedback::append(&data, &FeedbackEntry::new(session_up.clone(), id_up.clone(), 1, None));
        button.add_css_class("accent"); status_up.set_text("Feedback saved");
    });
    row.append(&up);
    let down = gtk::Button::with_label("👎"); down.add_css_class("flat"); down.set_tooltip_text(Some("Bad response"));
    let state_down = state.clone(); let status_down = status.clone(); let session_down = session.to_string(); let id_down = message_id.clone(); let window_down = window.clone();
    down.connect_clicked(move |button| {
        let state_reason = state_down.clone(); let data = state_reason.borrow().data_dir.clone();
        let session_reason = session_down.clone(); let id_reason = id_down.clone(); let status_reason = status_down.clone();
        prompt_text(&window_down, "What was wrong?", "", move |reason| {
            let reason = reason.trim().to_string();
            let _ = feedback::append(&data, &FeedbackEntry::new(session_reason.clone(), id_reason.clone(), -1, (!reason.is_empty()).then_some(reason)));
            status_reason.set_text("Feedback saved");
        });
        button.add_css_class("accent");
    });
    row.append(&down);
    let branch = gtk::Button::with_label("Branch"); branch.add_css_class("flat"); branch.set_tooltip_text(Some("Branch from this response"));
    let state_branch = state.clone(); let list_branch = list.clone(); let status_branch = status.clone(); let session_branch = session.to_string();
    branch.connect_clicked(move |_| {
        let (runtime, data) = { let st = state_branch.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
        let result = runtime.block_on(async {
            let source = Session::open(&data, &session_branch).await?;
            source.fork_at(&data, message_index.saturating_add(1), None).await
        });
        match result {
            Ok(fork) => {
                refresh_sessions(&state_branch, &list_branch);
                for index in 0.. {
                    let Some(row) = list_branch.row_at_index(index) else { break; };
                    if row.widget_name() == fork.id { list_branch.emit_by_name::<()>("row-activated", &[&row]); break; }
                }
                status_branch.set_text("Branch created");
            }
            Err(error) => status_branch.set_text(&format!("Branch failed: {error}")),
        }
    });
    row.append(&branch);
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, "\n");
    let line = buffer.line_count().saturating_sub(1);
    if let Some(line_start) = buffer.iter_at_line(line) {
        let line_end = buffer.end_iter();
        for tag in ["assistant-body", "md-code", "md-inline-code", "md-quote", "md-list"] {
            buffer.remove_tag_by_name(tag, &line_start, &line_end);
        }
    }
    let mut end = buffer.end_iter();
    let anchor = buffer.create_child_anchor(&mut end);
    view.add_child_at_anchor(&row, &anchor);
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn format_session(runtime: &Runtime, data: &Path, id: &str, format: &str) -> Option<(String, String)> {
    let session = runtime.block_on(Session::open(data, id)).ok()?;
    let messages = runtime.block_on(session.load_messages()).ok()?;
    let title = runtime.block_on(session::list_sessions(data)).ok()
        .and_then(|(items, _)| items.into_iter().find(|item| item.id == id).map(|item| item.title))
        .unwrap_or_else(|| "Altair chat".to_string());
    let mut text = String::new();
    for message in &messages {
        if message.role == "system" { continue; }
        let role = if message.role == "assistant" { "Altair" } else if message.role == "user" { "You" } else { "Tool" };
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
    if format == "html" { text = format!("<!doctype html><meta charset=\"utf-8\"><title>{}</title><body>{}</body>", html_escape(&title), text); }
    Some((title, text))
}

fn export_session(parent: &impl IsA<gtk::Window>, runtime: &Runtime, data: &Path, id: &str, format: &str) {
    let Some((title, text)) = format_session(runtime, data, id, format) else { return; };
    let chooser = gtk::FileChooserNative::builder().title("Export chat").transient_for(parent).action(gtk::FileChooserAction::Save).build();
    chooser.set_current_name(&format!("{}.{}", title.replace(['/', '\\'], "-"), format));
    chooser.connect_response(move |chooser, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(path) = chooser.file().and_then(|file| file.path()) { let _ = std::fs::write(path, &text); }
        }
        chooser.destroy();
    });
    chooser.show();
}

fn refresh_sessions(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    while let Some(child) = list.first_child() { list.remove(&child); }
    let st = state.borrow();
    let query = st.search.to_lowercase();
    for item in st.sessions.iter().filter(|item| item.workspace == st.workspace_id || item.workspace.is_empty()) {
        if !query.is_empty() && !item.title.to_lowercase().contains(&query) { continue; }
        let label = gtk::Label::new(Some(&item.title));
        label.set_xalign(0.0); label.set_ellipsize(gtk::pango::EllipsizeMode::End); label.set_hexpand(true);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let check = gtk::CheckButton::new();
        check.set_active(st.selected.contains(&item.id));
        let state_select = state.clone(); let id_select = item.id.clone();
        check.connect_toggled(move |check| {
            let mut st = state_select.borrow_mut();
            if check.is_active() { st.selected.insert(id_select.clone()); } else { st.selected.remove(&id_select); }
        });
        content.append(&check);
        content.append(&label);
        if item.pinned { let pin = gtk::Label::new(Some("PIN")); pin.add_css_class("caption"); pin.add_css_class("accent"); content.append(&pin); }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_widget_name(&item.id);
        list.append(&row);
    }
}

fn attachments_summary(state: &Rc<RefCell<AppState>>) -> String {
    let st = state.borrow();
    let mut parts = Vec::new();
    for (name, _) in &st.attachments { parts.push(format!("📄 {name}")); }
    for (name, _) in &st.images { parts.push(format!("🖼 {name}")); }
    parts.join("   ")
}

fn show_settings(parent: &impl IsA<gtk::Window>, state: &Rc<RefCell<AppState>>) {
    let window = gtk::Window::builder().title("Altair settings").transient_for(parent).modal(true).default_width(680).default_height(680).build();
    let header = adw::HeaderBar::new();
    let close = gtk::Button::with_label("Close");
    header.pack_end(&close);
    let page = adw::PreferencesPage::new();

    let account = adw::PreferencesGroup::new(); account.set_title("Account");
    {
        let st = state.borrow();
        let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
        let spec = profile_provider(&entry.profile);
        let row = adw::ActionRow::new(); row.set_title("Profile"); row.set_subtitle(&format!("{} · {} · {}", entry.name, spec.label, entry.profile.model));
        account.add(&row);
        let key = adw::ActionRow::new(); key.set_title("API key");
        key.set_subtitle(if profile_key(&st.home, &entry.profile).is_some() { "ready" } else { "missing — add it to ~/.config/altair/secrets.env" });
        account.add(&key);
    }

    let behavior = adw::PreferencesGroup::new(); behavior.set_title("Behavior");
    {
        let st = state.borrow();
        let current = st.reasoning_override.clone().or_else(|| st.profiles[st.current].profile.reasoning_effort.clone()).unwrap_or_else(|| "default".into());
        let reasoning = adw::ActionRow::new(); reasoning.set_title("Reasoning effort");
        let combo = gtk::ComboBoxText::new();
        for (id, label) in [("default", "Default"), ("low", "Low"), ("high", "High"), ("max", "Max")] { combo.append(Some(id), label); }
        combo.set_active_id(Some(&current));
        combo.set_valign(gtk::Align::Center);
        let state_reasoning = state.clone();
        combo.connect_changed(move |combo| {
            let id = combo.active_id().unwrap_or_else(|| "default".into());
            state_reasoning.borrow_mut().reasoning_override = if id == "default" { None } else { Some(id.to_string()) };
        });
        reasoning.add_suffix(&combo); behavior.add(&reasoning);

        let policy = adw::ActionRow::new(); policy.set_title("Tool policy");
        let combo = gtk::ComboBoxText::new();
        for (id, label) in [("read-only", "Read only"), ("write", "Write"), ("full", "Full")] { combo.append(Some(id), label); }
        let current = st.policy_override.map(|value| value.label()).unwrap_or_else(|| st.profiles[st.current].profile.tool_policy.as_deref().unwrap_or("read-only"));
        combo.set_active_id(Some(current)); combo.set_valign(gtk::Align::Center);
        let state_policy = state.clone();
        combo.connect_changed(move |combo| {
            state_policy.borrow_mut().policy_override = combo.active_id().as_deref().and_then(ToolPolicy::parse);
        });
        policy.add_suffix(&combo); behavior.add(&policy);
    }

    let skills = adw::PreferencesGroup::new(); skills.set_title("Skills");
    let state_skills = state.clone();
    for (name, _) in state_skills.borrow().skills.clone() {
        let row = adw::ActionRow::new(); row.set_title(&name);
        let toggle = gtk::Switch::new(); toggle.set_active(!state_skills.borrow().disabled_skills.contains(&name)); toggle.set_valign(gtk::Align::Center);
        let state_toggle = state_skills.clone(); let skill_name = name.clone();
        toggle.connect_active_notify(move |toggle| {
            let mut st = state_toggle.borrow_mut();
            if toggle.is_active() { st.disabled_skills.remove(&skill_name); } else { st.disabled_skills.insert(skill_name.clone()); }
        });
        row.add_suffix(&toggle); row.set_activatable_widget(Some(&toggle)); skills.add(&row);
    }
    if state_skills.borrow().skills.is_empty() { let row = adw::ActionRow::new(); row.set_title("No skills found"); skills.add(&row); }

    let plugins_group = adw::PreferencesGroup::new(); plugins_group.set_title("Plugins");
    let state_plugins = state.clone();
    let plugin_list: Vec<Plugin> = state_plugins.borrow().plugins.as_ref().clone();
    for plugin in plugin_list {
        let row = adw::ActionRow::new(); row.set_title(&plugin.name); row.set_subtitle(&plugin.description);
        let toggle = gtk::Switch::new(); toggle.set_active(!state_plugins.borrow().disabled_plugins.contains(&plugin.name)); toggle.set_valign(gtk::Align::Center);
        let state_toggle = state_plugins.clone(); let plugin_name = plugin.name.clone();
        toggle.connect_active_notify(move |toggle| {
            let mut st = state_toggle.borrow_mut();
            if toggle.is_active() { st.disabled_plugins.remove(&plugin_name); } else { st.disabled_plugins.insert(plugin_name.clone()); }
        });
        row.add_suffix(&toggle); row.set_activatable_widget(Some(&toggle)); plugins_group.add(&row);
    }
    if state_plugins.borrow().plugins.is_empty() { let row = adw::ActionRow::new(); row.set_title("No installed plugins"); plugins_group.add(&row); }

    let mcp = adw::PreferencesGroup::new(); mcp.set_title("MCP servers");
    {
        let st = state.borrow();
        for server in st.mcp_servers.iter() {
            let row = adw::ActionRow::new(); row.set_title(&server.name);
            row.set_subtitle(&format!("{} · {} tools", server.transport_name(), server.tools.len()));
            mcp.add(&row);
        }
        for failure in &st.mcp_failures {
            let row = adw::ActionRow::new(); row.set_title(&failure.name); row.set_subtitle(&failure.error); mcp.add(&row);
        }
        if st.mcp_servers.is_empty() && st.mcp_failures.is_empty() {
            let row = adw::ActionRow::new(); row.set_title("No MCP servers"); row.set_subtitle("~/.config/altair/mcp.json"); mcp.add(&row);
        }
    }

    page.add(&account); page.add(&behavior); page.add(&skills); page.add(&plugins_group); page.add(&mcp);
    let scroll = gtk::ScrolledWindow::builder().child(&page).vexpand(true).build();
    let toolbar = adw::ToolbarView::new(); toolbar.add_top_bar(&header); toolbar.set_content(Some(&scroll));
    window.set_child(Some(&toolbar));
    let close_window = window.clone();
    close.connect_clicked(move |_| close_window.close());
    window.present();
}

fn main() -> anyhow::Result<()> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let base = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let data_dir = home.join(".local/share/local-harness");
    let profiles = load_profiles(&home);
    if profiles.is_empty() { anyhow::bail!("no Altair profiles found"); }
    let runtime = Arc::new(Runtime::new()?);
    let workspaces = runtime.block_on(workspaces::list(&data_dir, &base)).unwrap_or_else(|_| vec![workspaces::home_workspace(&base)]);
    let home_workspace = workspaces::home_workspace(&base);
    let workspace = workspaces.iter().find(|item| item.id == home_workspace.id).cloned().unwrap_or(home_workspace);
    let sessions = runtime.block_on(session::list_sessions(&data_dir)).map(|(items, _)| items).unwrap_or_default();
    let mcp_path = home.join(".config/altair/mcp.json");
    let mcp = if mcp_path.is_file() { runtime.block_on(harness_engine::mcp::load(&mcp_path)).unwrap_or_default() } else { harness_engine::mcp::McpLoad::default() };
    let skills = harness_engine::agent::load_skills(Path::new(&workspace.path));
    let installed_plugins = Arc::new(plugins::load_installed().unwrap_or_default());
    let (tx, rx) = unbounded_channel();
    let state = Rc::new(RefCell::new(AppState {
        runtime: runtime.clone(), home: home.clone(), base: base.clone(), data_dir,
        profiles, current: 0, workspaces, workspace_id: workspace.id.clone(), workspace: PathBuf::from(&workspace.path),
        sessions, session: None, search: String::new(), busy: false, cancel: None, task: None,
        tx, rx: Some(rx), tool_rows: Vec::new(), tool_names: Vec::new(), reasoning_row: None, response_start: None,
        approval_session: false, attachments: Vec::new(), images: Vec::new(), selected: HashSet::new(),
        mcp_servers: Arc::new(mcp.servers), mcp_failures: mcp.failures,
        plugins: installed_plugins, skills, disabled_skills: HashSet::new(), disabled_plugins: HashSet::new(),
        reasoning_override: None, policy_override: None,
    }));

    let app = adw::Application::builder().application_id("org.siriusos.Altair.Gtk").build();
    app.connect_activate(move |app| {
        let window = adw::ApplicationWindow::builder().application(app).title("Altair GTK").default_width(1100).default_height(740).build();
        let header = adw::HeaderBar::new();
        let chat_title = gtk::Label::new(Some("New chat"));
        chat_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        chat_title.set_max_width_chars(36);
        header.set_title_widget(Some(&chat_title));
        let settings = gtk::Button::from_icon_name("emblem-system-symbolic");
        settings.set_tooltip_text(Some("Altair settings"));
        header.pack_end(&settings);
        let state_settings = state.clone(); let window_settings = window.clone();
        settings.connect_clicked(move |_| show_settings(&window_settings, &state_settings));

        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 6);
        sidebar.set_width_request(260); sidebar.set_size_request(260, -1);
        sidebar.set_margin_top(8); sidebar.set_margin_bottom(8); sidebar.set_margin_start(8); sidebar.set_margin_end(8);
        let workspace_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let workspace_combo = gtk::ComboBoxText::new();
        for item in &state.borrow().workspaces { workspace_combo.append(Some(&item.id), &item.name); }
        workspace_combo.set_active_id(Some(&state.borrow().workspace_id));
        let add_workspace = gtk::Button::from_icon_name("folder-new-symbolic");
        add_workspace.set_tooltip_text(Some("New workspace"));
        workspace_row.append(&workspace_combo); workspace_row.append(&add_workspace);
        let new_chat = gtk::Button::with_label("New chat");
        let export_format = gtk::ComboBoxText::new();
        for (id, label) in [("md", "Markdown"), ("json", "JSON"), ("html", "HTML"), ("txt", "Text")] { export_format.append(Some(id), label); }
        export_format.set_active_id(Some("md"));
        let export_selected = gtk::Button::with_label("Export selected");
        let export_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        export_row.append(&export_format); export_row.append(&export_selected);
        let mcp_button = gtk::Button::with_label("MCP");
        let tools_button = gtk::Button::with_label("Tools");
        let panel_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        panel_row.append(&mcp_button); panel_row.append(&tools_button);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Search chats…"));
        let session_list = gtk::ListBox::new();
        let session_scroll = gtk::ScrolledWindow::builder().child(&session_list).vexpand(true).build();
        sidebar.append(&workspace_row); sidebar.append(&new_chat); sidebar.append(&export_row); sidebar.append(&panel_row); sidebar.append(&search); sidebar.append(&session_scroll);

        let provider_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        provider_line.set_margin_top(6); provider_line.set_margin_bottom(6); provider_line.set_margin_start(12); provider_line.set_margin_end(12);
        let profile_combo = gtk::ComboBoxText::new();
        for entry in &state.borrow().profiles { profile_combo.append_text(&entry.name); }
        profile_combo.set_active(Some(0));
        let provider_label = gtk::Label::new(None); provider_label.add_css_class("dim-label");
        let key_label = gtk::Label::new(None); key_label.add_css_class("dim-label");
        provider_line.append(&gtk::Label::new(Some("Profile"))); provider_line.append(&profile_combo); provider_line.append(&provider_label); provider_line.append(&key_label);

        let chat = gtk::TextView::new();
        chat.set_editable(false); chat.set_cursor_visible(false); chat.set_wrap_mode(gtk::WrapMode::WordChar);
        let chat_scroll = gtk::ScrolledWindow::builder().child(&chat).vexpand(true).build();
        chat_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let input = gtk::TextView::new();
        input.set_wrap_mode(gtk::WrapMode::WordChar);
        input.set_top_margin(8); input.set_bottom_margin(8); input.set_left_margin(8); input.set_right_margin(8);
        let input_scroll = gtk::ScrolledWindow::builder().child(&input).min_content_height(72).max_content_height(160).build();
        input_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        input_scroll.set_hexpand(true);
        let send = gtk::Button::with_label("Send"); send.add_css_class("suggested-action");
        let stop = gtk::Button::with_label("Stop"); stop.set_sensitive(false);
        let status = gtk::Label::new(Some("ready")); status.set_xalign(0.0); status.add_css_class("dim-label");
        let input_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        input_row.set_margin_top(6); input_row.set_margin_bottom(10); input_row.set_margin_start(12); input_row.set_margin_end(12);
        send.set_valign(gtk::Align::Center); stop.set_valign(gtk::Align::Center);
        send.set_size_request(-1, 34); stop.set_size_request(-1, 34);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_valign(gtk::Align::Center);
        actions.append(&send); actions.append(&stop);
        input_row.append(&input_scroll); input_row.append(&actions);
        let attach_text = gtk::Button::with_label("Attach");
        let attach_image = gtk::Button::with_label("Image");
        let attachment_label = gtk::Label::new(None);
        attachment_label.set_xalign(0.0); attachment_label.add_css_class("dim-label"); attachment_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let attachment_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        attachment_bar.set_margin_start(12); attachment_bar.set_margin_end(12);
        attachment_bar.append(&attach_text); attachment_bar.append(&attach_image); attachment_bar.append(&attachment_label);
        let composer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        composer.append(&attachment_bar); composer.append(&input_row);
        let chat_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        chat_box.append(&provider_line); chat_box.append(&chat_scroll); chat_box.append(&tools); chat_box.append(&status); chat_box.append(&composer);

        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&sidebar)); split.set_end_child(Some(&chat_box));
        split.set_position(270); split.set_resize_start_child(false); split.set_shrink_start_child(false);
        let toolbar = adw::ToolbarView::new(); toolbar.add_top_bar(&header); toolbar.set_content(Some(&split));
        window.set_content(Some(&toolbar));

        let state_attach = state.clone(); let label_attach = attachment_label.clone(); let window_attach = window.clone();
        attach_text.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::builder().title("Attach text files").transient_for(&window_attach).action(gtk::FileChooserAction::Open).build();
            chooser.set_select_multiple(true);
            let state_pick = state_attach.clone(); let label_pick = label_attach.clone();
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    let files = chooser.files();
                    for index in 0..files.n_items() {
                        let Some(file) = files.item(index).and_then(|item| item.downcast::<gtk::gio::File>().ok()) else { continue; };
                        let Some(path) = file.path() else { continue; };
                        let Ok(metadata) = std::fs::metadata(&path) else { continue; };
                        if metadata.len() > 200_000 { continue; }
                        let Ok(content) = std::fs::read_to_string(&path) else { continue; };
                        let name = path.file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                        state_pick.borrow_mut().attachments.push((name, content));
                    }
                    label_pick.set_text(&attachments_summary(&state_pick));
                }
                chooser.destroy();
            });
            chooser.show();
        });

        let state_image = state.clone(); let label_image = attachment_label.clone(); let window_image = window.clone();
        attach_image.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::builder().title("Attach images").transient_for(&window_image).action(gtk::FileChooserAction::Open).build();
            chooser.set_select_multiple(true);
            let filter = gtk::FileFilter::new(); filter.set_name(Some("Images")); filter.add_mime_type("image/*"); chooser.add_filter(&filter);
            let state_pick = state_image.clone(); let label_pick = label_image.clone();
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    let files = chooser.files();
                    for index in 0..files.n_items() {
                        let Some(file) = files.item(index).and_then(|item| item.downcast::<gtk::gio::File>().ok()) else { continue; };
                        let Some(path) = file.path() else { continue; };
                        let Ok(metadata) = std::fs::metadata(&path) else { continue; };
                        if metadata.len() > 8 * 1024 * 1024 { continue; }
                        let Ok(bytes) = std::fs::read(&path) else { continue; };
                        let name = path.file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
                        let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("png");
                        let mime = match ext.to_ascii_lowercase().as_str() { "jpg" | "jpeg" => "image/jpeg", "webp" => "image/webp", "gif" => "image/gif", "svg" => "image/svg+xml", _ => "image/png" };
                        let data = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
                        state_pick.borrow_mut().images.push((name, data));
                    }
                    label_pick.set_text(&attachments_summary(&state_pick));
                }
                chooser.destroy();
            });
            chooser.show();
        });

        let refresh_labels = {
            let state = state.clone(); let provider_label = provider_label.clone(); let key_label = key_label.clone();
            Rc::new(move || {
                let st = state.borrow();
                let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
                let spec = profile_provider(&entry.profile);
                provider_label.set_text(&format!("{} · {}", spec.label, entry.profile.model));
                key_label.set_text(if profile_key(&st.home, &entry.profile).is_some() { "key ready" } else { "key missing" });
            })
        };
        refresh_labels();
        refresh_sessions(&state, &session_list);

        let state_export = state.clone(); let format_export = export_format.clone(); let status_export = status.clone(); let window_export = window.clone();
        export_selected.connect_clicked(move |_| {
            let ids: Vec<String> = state_export.borrow().selected.iter().cloned().collect();
            if ids.is_empty() { status_export.set_text("select one or more chats first"); return; }
            let format = format_export.active_id().unwrap_or_else(|| "md".into()).to_string();
            let chooser = gtk::FileChooserNative::builder().title("Export selected chats").transient_for(&window_export).action(gtk::FileChooserAction::SelectFolder).build();
            let state_write = state_export.clone(); let status_write = status_export.clone(); let format_write = format;
            chooser.connect_response(move |chooser, response| {
                if response == gtk::ResponseType::Accept {
                    if let Some(dir) = chooser.file().and_then(|file| file.path()) {
                        let (runtime, data) = { let st = state_write.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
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

        let state_mcp = state.clone(); let window_mcp = window.clone();
        mcp_button.connect_clicked(move |_| {
            let st = state_mcp.borrow();
            let mut body = String::new();
            for server in st.mcp_servers.iter() {
                body.push_str(&format!("{}\n  transport: {}\n  tools:\n", server.name, server.transport_name()));
                for tool in &server.tools { body.push_str(&format!("    · {}\n", tool.name)); }
                body.push('\n');
            }
            for failure in &st.mcp_failures { body.push_str(&format!("{}: {}\n", failure.name, failure.error)); }
            if body.is_empty() { body.push_str("No MCP servers configured.\n\nConfiguration: ~/.config/altair/mcp.json"); }
            drop(st);
            let dialog = adw::MessageDialog::new(Some(&window_mcp), Some("MCP servers"), Some(&body));
            dialog.add_response("close", "Close");
            dialog.present();
        });

        let state_tools = state.clone(); let window_tools = window.clone();
        tools_button.connect_clicked(move |_| {
            let st = state_tools.borrow();
            let mut body = String::new();
            if st.tool_names.is_empty() {
                body.push_str("No tool calls in this chat yet.");
            } else {
                body.push_str("Recent tool calls:\n\n");
                for name in st.tool_names.iter().rev().take(30) { body.push_str(&format!("· {name}\n")); }
            }
            drop(st);
            let dialog = adw::MessageDialog::new(Some(&window_tools), Some("Tools"), Some(&body));
            dialog.add_response("close", "Close");
            dialog.present();
        });

        let session_context = gtk::GestureClick::new();
        session_context.set_button(3);
        let state_context = state.clone(); let list_context = session_list.clone(); let window_context = window.clone();
        let chat_context = chat.clone(); let tools_context = tools.clone(); let title_context = chat_title.clone(); let status_context = status.clone();
        session_context.connect_pressed(move |_, _, _, y| {
            let Some(row) = list_context.row_at_y(y as i32) else { return; };
            let id = row.widget_name().to_string();
            list_context.select_row(Some(&row));
            let popover = gtk::Popover::new();
            popover.set_parent(&row); popover.set_has_arrow(false);
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let rename = gtk::Button::with_label("Rename");
            let pin = gtk::Button::with_label("Pin / unpin");
            let delete = gtk::Button::with_label("Delete");
            let export_md = gtk::Button::with_label("Export Markdown");
            let export_json = gtk::Button::with_label("Export JSON");
            let export_html = gtk::Button::with_label("Export HTML");
            let export_txt = gtk::Button::with_label("Export text");
            for button in [&rename, &pin, &delete, &export_md, &export_json, &export_html, &export_txt] { button.add_css_class("flat"); button.set_halign(gtk::Align::Start); menu.append(button); }
            popover.set_child(Some(&menu));

            let state_rename = state_context.clone(); let list_rename = list_context.clone(); let window_rename = window_context.clone(); let id_rename = id.clone(); let pop_rename = popover.clone();
            rename.connect_clicked(move |_| {
                pop_rename.popdown();
                let initial = state_rename.borrow().sessions.iter().find(|item| item.id == id_rename).map(|item| item.title.clone()).unwrap_or_default();
                let state_prompt = state_rename.clone(); let list_prompt = list_rename.clone(); let id_prompt = id_rename.clone();
                prompt_text(&window_rename, "Rename chat", &initial, move |name| {
                    let (runtime, data) = { let st = state_prompt.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                    update_session_meta(&runtime, &data, &id_prompt, Some(name.clone()), None);
                    if let Some(item) = state_prompt.borrow_mut().sessions.iter_mut().find(|item| item.id == id_prompt) { item.title = name; }
                    refresh_sessions(&state_prompt, &list_prompt);
                });
            });
            let state_pin = state_context.clone(); let list_pin = list_context.clone(); let id_pin = id.clone(); let pop_pin = popover.clone();
            pin.connect_clicked(move |_| {
                pop_pin.popdown();
                let target = state_pin.borrow().sessions.iter().find(|item| item.id == id_pin).map(|item| !item.pinned).unwrap_or(true);
                let (runtime, data) = { let st = state_pin.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                update_session_meta(&runtime, &data, &id_pin, None, Some(target));
                if let Some(item) = state_pin.borrow_mut().sessions.iter_mut().find(|item| item.id == id_pin) { item.pinned = target; }
                refresh_sessions(&state_pin, &list_pin);
            });
            let state_delete = state_context.clone(); let list_delete = list_context.clone(); let id_delete = id.clone(); let pop_delete = popover.clone();
            let chat_delete = chat_context.clone(); let tools_delete = tools_context.clone(); let title_delete = title_context.clone(); let status_delete = status_context.clone();
            delete.connect_clicked(move |_| {
                pop_delete.popdown();
                let (runtime, data) = { let st = state_delete.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                if let Ok(session) = runtime.block_on(Session::open(&data, &id_delete)) { let _ = runtime.block_on(session.trash(&data)); }
                let is_current = state_delete.borrow().session.as_deref() == Some(id_delete.as_str());
                let mut st = state_delete.borrow_mut();
                st.sessions.retain(|item| item.id != id_delete);
                if is_current { st.session = None; }
                drop(st);
                if is_current {
                    chat_delete.buffer().set_text("");
                    while let Some(child) = tools_delete.first_child() { tools_delete.remove(&child); }
                    title_delete.set_text("New chat"); status_delete.set_text("ready");
                }
                refresh_sessions(&state_delete, &list_delete);
            });
            for (button, format) in [(&export_md, "md"), (&export_json, "json"), (&export_html, "html"), (&export_txt, "txt")] {
                let state_export = state_context.clone(); let window_export = window_context.clone();
                let id_export = id.clone(); let pop_export = popover.clone();
                button.connect_clicked(move |_| {
                    pop_export.popdown();
                    let (runtime, data) = { let st = state_export.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                    export_session(&window_export, &runtime, &data, &id_export, format);
                });
            }
            popover.popup();
        });
        session_list.add_controller(session_context);

        let state_profile = state.clone(); let refresh_profile = refresh_labels.clone();
        profile_combo.connect_changed(move |combo| { if let Some(index) = combo.active() { state_profile.borrow_mut().current = index as usize; refresh_profile(); } });
        let state_search = state.clone(); let list_search = session_list.clone();
        search.connect_search_changed(move |entry| { state_search.borrow_mut().search = entry.text().to_string(); refresh_sessions(&state_search, &list_search); });

        let state_ws = state.clone(); let list_ws = session_list.clone();
        workspace_combo.connect_changed(move |combo| {
            if let Some(id) = combo.active_id() {
                let mut st = state_ws.borrow_mut();
                if let Some(workspace) = st.workspaces.iter().find(|item| item.id == id.as_str()).cloned() {
                    st.workspace_id = workspace.id; st.workspace = PathBuf::from(workspace.path);
                }
                drop(st);
                refresh_sessions(&state_ws, &list_ws);
            }
        });

        let state_add_ws = state.clone(); let window_add_ws = window.clone(); let combo_add_ws = workspace_combo.clone();
        add_workspace.connect_clicked(move |_| {
            let state = state_add_ws.clone(); let combo = combo_add_ws.clone();
            prompt_text(&window_add_ws, "New workspace", "", move |name| {
                if name.trim().is_empty() { return; }
                let st = state.borrow(); let runtime = st.runtime.clone(); let data = st.data_dir.clone(); let base = st.base.clone();
                drop(st);
                if let Ok(workspace) = runtime.block_on(workspaces::create(&data, &base, &name, "")) {
                    let mut st = state.borrow_mut(); st.workspaces.push(workspace.clone()); st.workspace_id = workspace.id.clone(); st.workspace = PathBuf::from(&workspace.path);
                    drop(st); combo.append(Some(&workspace.id), &workspace.name); combo.set_active_id(Some(&workspace.id));
                }
            });
        });

        let state_new = state.clone(); let chat_new = chat.clone(); let tools_new = tools.clone(); let title_new = chat_title.clone(); let status_new = status.clone(); let attachment_new = attachment_label.clone();
        new_chat.connect_clicked(move |_| {
            state_new.borrow_mut().session = None; chat_new.buffer().set_text("");
            state_new.borrow_mut().attachments.clear(); state_new.borrow_mut().images.clear(); attachment_new.set_text("");
            while let Some(child) = tools_new.first_child() { tools_new.remove(&child); }
            title_new.set_text("New chat"); status_new.set_text("ready");
        });

        let state_open = state.clone(); let chat_open = chat.clone(); let tools_open = tools.clone(); let title_open = chat_title.clone(); let list_open = session_list.clone();
        let window_open = window.clone(); let status_open = status.clone();
        session_list.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            let (runtime, data, title) = { let st = state_open.borrow(); (st.runtime.clone(), st.data_dir.clone(), st.sessions.iter().find(|item| item.id == id).map(|item| item.title.clone()).unwrap_or_else(|| "Chat".into())) };
            title_open.set_text(&title);
            if let Ok(session) = runtime.block_on(Session::open(&data, &id)) {
                if let Ok(history) = runtime.block_on(session.load_messages()) {
                    chat_open.buffer().set_text("");
                    while let Some(child) = tools_open.first_child() { tools_open.remove(&child); }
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
                            let label = gtk::Label::new(Some(&content)); label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
                            let expander = gtk::Expander::new(Some("Tool output")); expander.set_child(Some(&label)); tools_open.append(&expander); continue;
                        }
                        let role = if message.role == "assistant" { "Altair" } else if message.role == "user" { "You" } else { continue };
                        if role != last_role { append_role(&chat_open, role); last_role = role; }
                        if role == "Altair" {
                            append_markdown(&chat_open, &format!("{content}\n"));
                            if action_after[message_index] {
                                add_message_actions(&chat_open, &window_open, &id, message_index, &content, &state_open, &list_open, &status_open);
                            }
                        } else {
                            append_tagged(&chat_open, &format!("{content}\n"), "user-body");
                        }
                    }
                }
                state_open.borrow_mut().session = Some(id);
            }
            list_open.unselect_all();
        });

        let state_send = state.clone(); let chat_send = chat.clone(); let input_send = input.clone(); let status_send = status.clone();
        let send_button = send.clone(); let stop_send = stop.clone(); let tools_send = tools.clone(); let title_send = chat_title.clone();
        let list_send = session_list.clone();
        let window_send = window.clone(); let attachment_send = attachment_label.clone();
        send.connect_clicked(move |_| {
            let prompt = { let buffer = input_send.buffer(); buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string() };
            if prompt.trim().is_empty() { return; }
            let mut st = state_send.borrow_mut();
            if st.busy { return; }
            let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
            let cancel = Arc::new(AtomicBool::new(false));
            let (tx, rx) = unbounded_channel();
            let approver = Arc::new(UiApprover(tx.clone()));
            let disabled_skills: Vec<String> = st.disabled_skills.iter().cloned().collect();
            let disabled_plugins: Vec<String> = st.disabled_plugins.iter().cloned().collect();
            let policy_override = st.policy_override;
            let reasoning_override = st.reasoning_override.clone();
            let config = match build_config(&st.home, &st.workspace, &st.data_dir, &entry.profile, cancel.clone(), approver, st.mcp_servers.clone(), st.plugins.clone(), &disabled_skills, &disabled_plugins, policy_override, reasoning_override.as_deref()) {
                Ok(config) => config, Err(error) => { status_send.set_text(&format!("{error}")); return; }
            };
            let mut request = prompt.clone();
            for (name, content) in &st.attachments { request.push_str(&format!("\n\nAttached file: {name}\n```\n{content}\n```")); }
            let images: Vec<String> = st.images.iter().map(|(_, data)| data.clone()).collect();
            st.attachments.clear(); st.images.clear(); attachment_send.set_text("");
            if title_send.text() == "New chat" { title_send.set_text(&prompt.chars().take(50).collect::<String>()); }
            let session_id = st.session.clone();
            let workspace = st.workspaces.iter().find(|item| item.id == st.workspace_id).cloned();
            let data = st.data_dir.clone();
            st.busy = true; st.cancel = Some(cancel); status_send.set_text("sending…");
            append_role(&chat_send, "You"); append_tagged(&chat_send, &format!("{request}\n"), "user-body");
            append_role(&chat_send, "Altair");
            let mark = chat_send.buffer().create_mark(None, &chat_send.buffer().end_iter(), true);
            st.response_start = Some(mark);
            input_send.buffer().set_text(""); send_button.set_sensitive(false); stop_send.set_sensitive(true);
            st.tx = tx.clone(); st.rx = Some(rx);
            let rt = st.runtime.clone();
            st.task = Some(rt.spawn(async move {
                let (session, history) = if let Some(id) = session_id {
                    match Session::open(&data, &id).await {
                        Ok(session) => match session.load_messages().await { Ok(history) => (session, history), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    }
                } else {
                    match Session::create(&data, &config.model).await {
                        Ok(session) => {
                            if let Some(workspace) = workspace {
                                let _ = session.append(serde_json::json!({"type": "workspace", "id": workspace.id, "name": workspace.name, "path": workspace.path})).await;
                            }
                            (session, Vec::new())
                        }
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    }
                };
                let mut sink = Sink(tx.clone());
                if let Err(error) = run_with_images(config, &session, &request, history, images, &mut sink).await { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); }
            }));
            drop(st);

            let state_poll = state_send.clone(); let chat_poll = chat_send.clone(); let tools_poll = tools_send.clone();
            let status_poll = status_send.clone(); let stop_poll = stop_send.clone(); let send_poll = send_button.clone();
            let list_poll = list_send.clone(); let window_poll = window_send.clone();
            gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
                let mut st = state_poll.borrow_mut();
                let mut events = Vec::new();
                if let Some(rx) = &mut st.rx { while let Ok(event) = rx.try_recv() { events.push(event); } }
                for event in events {
                    match event {
                        UiEvent::Session(id) => st.session = Some(id),
                        UiEvent::Token(text) => append(&chat_poll, &text),
                        UiEvent::Reasoning(text) => {
                            if let Some((_, label)) = &st.reasoning_row { let mut current = label.text().to_string(); current.push_str(&text); label.set_text(&current); }
                            else {
                                let label = gtk::Label::new(Some(&text)); label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
                                let expander = gtk::Expander::new(Some("Thinking…")); expander.set_expanded(true); expander.set_child(Some(&label));
                                tools_poll.append(&expander); st.reasoning_row = Some((expander, label));
                            }
                        }
                        UiEvent::ToolCall { name, arguments } => {
                            let args = gtk::Label::new(Some(&arguments)); args.set_xalign(0.0); args.set_wrap(true); args.set_selectable(true);
                            let result = gtk::Label::new(Some("")); result.set_xalign(0.0); result.set_wrap(true); result.set_selectable(true);
                            let parsed = serde_json::from_str::<serde_json::Value>(&arguments).ok();
                            let path = parsed.as_ref().and_then(|value| value.get("path")).and_then(|value| value.as_str()).map(str::to_string);
                            let is_file = matches!(name.as_str(), "write_file" | "edit_file");
                            if is_file {
                                if let Some(path) = path {
                                    let filename = std::path::Path::new(&path).file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
                                    let added = parsed.as_ref().and_then(|value| value.get("content")).and_then(|value| value.as_str()).map(|value| value.lines().count()).unwrap_or(0);
                                    let stats = gtk::Label::new(Some(&format!("+{added} −0")));
                                    stats.add_css_class("caption");
                                    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                                    header.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
                                    let title = gtk::Label::new(Some(&filename)); title.set_xalign(0.0); title.set_hexpand(true); title.set_selectable(true);
                                    let copy = gtk::Button::from_icon_name("edit-copy-symbolic"); copy.add_css_class("flat"); copy.set_tooltip_text(Some("Copy path"));
                                    let path_copy = path.clone();
                                    copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&path_copy); } });
                                    let open = gtk::Button::with_label("Open"); open.add_css_class("flat");
                                    let path_open = path.clone();
                                    open.connect_clicked(move |_| { let _ = std::process::Command::new("xdg-open").arg(&path_open).spawn(); });
                                    header.append(&title); header.append(&stats); header.append(&copy); header.append(&open);
                                    let details = gtk::Expander::new(Some("Details"));
                                    let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 4); detail_box.append(&args); detail_box.append(&result);
                                    details.set_child(Some(&detail_box));
                                    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                                    body.set_margin_top(8); body.set_margin_bottom(8); body.set_margin_start(10); body.set_margin_end(10);
                                    body.append(&header); body.append(&details);
                                    let frame = gtk::Frame::new(None); frame.add_css_class("file-card"); frame.set_child(Some(&body));
                                    frame.set_margin_start(12); frame.set_margin_end(12); frame.set_margin_bottom(4);
                                    tools_poll.append(&frame);
                                    st.tool_names.push(name.clone());
                                    st.tool_rows.push(ToolRow { args, result, file: Some(FileCard { stats, path }) });
                                }
                            } else {
                                let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.append(&args); content.append(&result);
                                let expander = gtk::Expander::new(Some(&format!("Tool: {name}"))); expander.set_child(Some(&content)); tools_poll.append(&expander);
                                st.tool_names.push(name.clone());
                                st.tool_rows.push(ToolRow { args, result, file: None });
                            }
                        }
                        UiEvent::ToolResult(result) => {
                            if let Some(row) = st.tool_rows.last() {
                                row.result.set_text(&result);
                                if let Some(file) = &row.file {
                                    let (added, removed) = file_diff_stats(&result);
                                    if added + removed > 0 { file.stats.set_text(&format!("+{added} −{removed}")); }
                                }
                            }
                        }
                        UiEvent::Approval { request, responder } => {
                            if st.approval_session {
                                let _ = responder.send(true);
                            } else {
                                let dialog = adw::MessageDialog::new(Some(&window_poll), Some("Approval required"), Some(&format!("{} {}\n\n{}", request.name, request.arguments, request.reason)));
                                dialog.add_response("deny", "Deny");
                                dialog.add_response("session", "Until done");
                                dialog.add_response("approve", "Approve");
                                dialog.set_default_response(Some("session"));
                                dialog.set_response_appearance("session", adw::ResponseAppearance::Suggested);
                                dialog.set_response_appearance("deny", adw::ResponseAppearance::Destructive);
                                let pending = Rc::new(RefCell::new(Some(responder)));
                                let pending_click = pending.clone();
                                let state_approval = state_poll.clone();
                                dialog.connect_response(None, move |_, response| {
                                    let approved = response == "approve" || response == "session";
                                    if response == "session" { state_approval.borrow_mut().approval_session = true; }
                                    if let Some(responder) = pending_click.borrow_mut().take() { let _ = responder.send(approved); }
                                });
                                dialog.present();
                            }
                        }
                        UiEvent::Done => {
                            let response = if let Some(mark) = st.response_start.take() {
                                let buffer = chat_poll.buffer();
                                let start = buffer.iter_at_mark(&mark);
                                let end = buffer.end_iter();
                                let content = buffer.text(&start, &end, false).to_string();
                                render_markdown_response(&chat_poll, &mark);
                                Some(content)
                            } else { None };
                            if let Some((expander, _)) = st.reasoning_row.take() { expander.set_label(Some("Analysis completed")); expander.set_expanded(false); }
                            let session = st.session.clone();
                            st.busy = false; st.cancel = None; st.task = None; st.approval_session = false; status_poll.set_text("ready");
                            stop_poll.set_sensitive(false); send_poll.set_sensitive(true);
                            drop(st);
                            if let (Some(session), Some(content)) = (session, response) {
                                add_message_actions(&chat_poll, &window_poll, &session, usize::MAX, &content, &state_poll, &list_poll, &status_poll);
                            }
                            refresh_sessions(&state_poll, &list_poll);
                            return gtk::glib::ControlFlow::Break;
                        }
                        UiEvent::Error(error) => {
                            st.busy = false; st.cancel = None; st.task = None; st.approval_session = false; status_poll.set_text(&error);
                            append(&chat_poll, &format!("\nError: {error}\n")); stop_poll.set_sensitive(false); send_poll.set_sensitive(true);
                            return gtk::glib::ControlFlow::Break;
                        }
                    }
                }
                gtk::glib::ControlFlow::Continue
            });
        });

        stop.connect_clicked({
            let state = state.clone(); let status = status.clone(); let stop = stop.clone(); let send = send.clone();
            move |_| {
                let mut st = state.borrow_mut();
                if let Some(cancel) = &st.cancel { cancel.store(true, Ordering::Relaxed); }
                if let Some(task) = st.task.take() { task.abort(); }
                st.busy = false; st.cancel = None; status.set_text("stopped"); stop.set_sensitive(false); send.set_sensitive(true);
            }
        });

        window.present();
    });
    app.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_engine::llm::Message;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("altair-gtk-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn profile(provider: &str, model: &str, env: &str) -> Profile {
        Profile {
            model: model.into(), endpoint: None, provider: Some(provider.into()), api_key_env: Some(env.into()),
            context_limit: None, max_tokens: None, temperature: None, think: None, reasoning_effort: None,
            max_depth: None, max_children: None, tool_policy: None, allow_tools: None, deny_tools: None,
        }
    }

    #[test]
    fn missing_key_reports_instead_of_sending() {
        let home = temp_dir("missing-key");
        std::fs::create_dir_all(home.join(".config/altair")).unwrap();
        let result = build_config(
            &home, &home, &home.join("data"), &profile("deepseek", "deepseek-chat", "DEEPSEEK_API_KEY"),
            Arc::new(AtomicBool::new(false)), harness_engine::approval::deny(), Arc::new(Vec::new()), Arc::new(Vec::new()),
            &[], &[], None, None,
        );
        let error = match result { Ok(_) => panic!("missing key unexpectedly built a config"), Err(error) => error };
        assert!(error.to_string().contains("missing DEEPSEEK_API_KEY"), "{error}");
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
    }
}
