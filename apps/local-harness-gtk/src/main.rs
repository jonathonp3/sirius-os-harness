use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use libadwaita as adw;
use adw::prelude::*;
use gtk4 as gtk;
use gtk::prelude::*;
use harness_engine::agent::{self, Config, EventSink};
use harness_engine::feedback::{self, FeedbackEntry};
use harness_engine::plugins::{self, Plugin};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::session::{self, Session, SessionSummary};
use harness_engine::mcp::{self, McpFailure, McpServer};
use harness_engine::automations::{self, AutomationTask};
use harness_engine::tools::{ToolPolicy, ToolScopes};
use harness_engine::workspaces::{self, Workspace};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;
use std::sync::atomic::{AtomicBool, Ordering};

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
    data: PathBuf,
    base: PathBuf,
    workspace: PathBuf,
    workspace_id: String,
    workspaces: Vec<Workspace>,
    theme: Theme,
    endpoint: String,
    model: String,
    session: Option<String>,
    sessions: Vec<SessionSummary>,
    rx: Option<UnboundedReceiver<UiEvent>>,
    tx: UnboundedSender<UiEvent>,
    busy: bool,
    tool_rows: Vec<ToolRow>,
    pending: Option<(ApprovalRequest, oneshot::Sender<bool>)>,
    approval_session: bool,
    reasoning_row: Option<(gtk::Expander, gtk::Label)>,
    response_start: Option<gtk::TextMark>,
    mcp_path: PathBuf,
    mcp_servers: Arc<Vec<Arc<McpServer>>>,
    mcp_failures: Vec<McpFailure>,
    tasks: Vec<AutomationTask>,
    search: String,
    cancel: Option<Arc<AtomicBool>>,
    task: Option<tokio::task::JoinHandle<()>>,
    selected: HashSet<String>,
    plugins: Arc<Vec<Plugin>>,
    skills: Vec<(String, String)>,
    disabled_skills: HashSet<String>,
    disabled_plugins: HashSet<String>,
    disabled_file: PathBuf,
}

fn input_text(view: &sourceview5::View) -> String {
    let buffer = view.buffer();
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string()
}

fn input_clear(view: &sourceview5::View) {
    view.buffer().set_text("");
}

fn ensure_chat_tags(buffer: &gtk::TextBuffer) {
    if buffer.tag_table().lookup("user-body").is_some() { register_chat_buffer(buffer); return; }
    let palette = current_chat_palette();
    buffer.create_tag(Some("role-label"), &[("weight", &700i32), ("scale", &0.9f64), ("foreground", &palette.role_fg)]);
    buffer.create_tag(Some("user-body"), &[("paragraph-background", &palette.user_bg), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &8i32), ("pixels-below-lines", &8i32), ("weight", &400i32)]);
    buffer.create_tag(Some("assistant-body"), &[("paragraph-background", &palette.agent_bg), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &8i32), ("pixels-below-lines", &8i32)]);
    register_chat_buffer(buffer);
}

fn append_role(view: &gtk::TextView, role: &str) {
    let buffer = view.buffer();
    ensure_chat_tags(&buffer);
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, &format!("\n{role}\n"), &["role-label"]);
}

fn append_tagged(view: &gtk::TextView, text: &str, tag: &str) {
    let buffer = view.buffer();
    ensure_chat_tags(&buffer);
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, text, &[tag]);
}

fn append(view: &gtk::TextView, text: &str) {
    let buffer = view.buffer();
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
}

fn ensure_markdown_tags(buffer: &gtk::TextBuffer) {
    if buffer.tag_table().lookup("md-h1").is_some() { register_chat_buffer(buffer); return; }
    let palette = current_chat_palette();
    buffer.create_tag(Some("md-h1"), &[("weight", &800i32), ("scale", &1.7f64), ("foreground", &palette.heading_fg), ("pixels-above-lines", &12i32), ("pixels-below-lines", &5i32)]);
    buffer.create_tag(Some("md-h2"), &[("weight", &700i32), ("scale", &1.4f64), ("foreground", &palette.heading_fg), ("pixels-above-lines", &10i32), ("pixels-below-lines", &4i32)]);
    buffer.create_tag(Some("md-h3"), &[("weight", &700i32), ("scale", &1.2f64), ("foreground", &palette.heading_fg), ("pixels-above-lines", &8i32)]);
    buffer.create_tag(Some("md-bold"), &[("weight", &700i32)]);
    buffer.create_tag(Some("md-code"), &[("family", &"monospace"), ("foreground", &palette.code_fg), ("background", &palette.code_bg), ("left-margin", &12i32), ("right-margin", &12i32), ("pixels-above-lines", &2i32), ("pixels-below-lines", &2i32)]);
    buffer.create_tag(Some("md-inline-code"), &[("family", &"monospace"), ("foreground", &palette.inline_fg), ("background", &palette.inline_bg), ("weight", &600i32)]);
    buffer.create_tag(Some("md-link"), &[("foreground", &palette.link_fg), ("underline", &gtk::pango::Underline::Single)]);
    buffer.create_tag(Some("md-quote"), &[("foreground", &palette.role_fg), ("style", &gtk::pango::Style::Italic)]);
    buffer.create_tag(Some("md-list"), &[("foreground", &palette.role_fg)]);
    register_chat_buffer(buffer);
}

fn append_markdown_inline(buffer: &gtk::TextBuffer, text: &str) {
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(start) = rest.find("**") {
            if let Some(end) = rest[start + 2..].find("**") {
                if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                let bold = &rest[start + 2..start + 2 + end];
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, bold, &["md-bold"]);
                rest = &rest[start + 2 + end + 2..];
                continue;
            }
        }
        if let Some(start) = rest.find('`') {
            if let Some(end) = rest[start + 1..].find('`') {
                if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                let code = &rest[start + 1..start + 1 + end];
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, code, &["md-inline-code"]);
                rest = &rest[start + 1 + end + 1..];
                continue;
            }
        }
        if let Some(start) = rest.find('[') {
            if let Some(mid) = rest[start..].find("](") {
                if let Some(end) = rest[start + mid + 2..].find(')') {
                    if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                    let label = &rest[start + 1..start + mid];
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, label, &["md-link"]);
                    rest = &rest[start + mid + 2 + end + 1..];
                    continue;
                }
            }
        }
        let mut iter = buffer.end_iter();
        buffer.insert(&mut iter, rest);
        break;
    }
}

fn append_markdown(view: &gtk::TextView, text: &str) {
    let buffer = view.buffer();
    ensure_markdown_tags(&buffer);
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
            else if let Some(value) = trimmed.strip_prefix("> ") { (Some("md-quote"), value) }
            else if trimmed == "---" || trimmed == "***" { (None, "────────") }
            else if let Some(value) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, "• ", &["md-list"]);
                (Some("md-list"), value)
            }
            else { (None, line) };
        if let Some(tag) = tag {
            let mut iter = buffer.end_iter();
            buffer.insert_with_tags_by_name(&mut iter, &format!("{content}\n"), &[tag]);
        } else {
            append_markdown_inline(&buffer, content);
            let mut end = buffer.end_iter();
            buffer.insert(&mut end, "\n");
        }
    }
}

fn render_markdown_response(view: &gtk::TextView, mark: &gtk::TextMark) {
    let buffer = view.buffer();
    ensure_chat_tags(&buffer);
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

fn refresh_sessions(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    while let Some(child) = list.first_child() { list.remove(&child); }
    let query = state.borrow().search.to_lowercase();
    let mut sessions = state.borrow().sessions.clone();
    sessions.sort_by_key(|session| (!session.pinned, std::cmp::Reverse(session.updated_at)));
    for summary in sessions.into_iter().filter(|session| query.is_empty() || session.title.to_lowercase().contains(&query)) {
        let label = gtk::Label::new(Some(&summary.title));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(26);
        let check = gtk::CheckButton::new();
        check.set_active(state.borrow().selected.contains(&summary.id));
        let state_check = state.clone();
        let id_check = summary.id.clone();
        check.connect_toggled(move |check| {
            let mut st = state_check.borrow_mut();
            if check.is_active() { st.selected.insert(id_check.clone()); } else { st.selected.remove(&id_check); }
        });
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.set_margin_top(5); content.set_margin_bottom(5); content.set_margin_start(8); content.set_margin_end(8);
        content.append(&check); content.append(&label);
        if summary.pinned { let pin = gtk::Label::new(Some("PIN")); pin.add_css_class("accent"); pin.add_css_class("caption"); content.append(&pin); }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_widget_name(&summary.id);
        list.append(&row);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme { System, Light, Dark, Sepia, SolarizedLight, Xterm }

struct ChatPalette {
    user_bg: &'static str,
    agent_bg: &'static str,
    inline_bg: &'static str,
    inline_fg: &'static str,
    code_bg: &'static str,
    code_fg: &'static str,
    heading_fg: &'static str,
    link_fg: &'static str,
    role_fg: &'static str,
}

fn chat_palette(theme: Theme) -> ChatPalette {
    match theme {
        Theme::SolarizedLight => ChatPalette {
            user_bg: "#F6EFDC", agent_bg: "#FFFFFF", inline_bg: "#FBE7C6", inline_fg: "#1f1f1f",
            code_bg: "#FFFFFF", code_fg: "#268BD2", heading_fg: "#1f1f1f", link_fg: "#268BD2", role_fg: "#657B83",
        },
        Theme::Xterm => ChatPalette {
            user_bg: "#1A1A1A", agent_bg: "#000000", inline_bg: "#333300", inline_fg: "#FFFF00",
            code_bg: "#050505", code_fg: "#00FFFF", heading_fg: "#FFFF00", link_fg: "#5C5CFF", role_fg: "#B0B0B0",
        },
        Theme::Sepia => ChatPalette {
            user_bg: "#EFE2C8", agent_bg: "#FFFAF0", inline_bg: "#F3DFB7", inline_fg: "#3b2f2f",
            code_bg: "#FFFAF0", code_fg: "#8A5A00", heading_fg: "#3b2f2f", link_fg: "#8A5A00", role_fg: "#6b5a45",
        },
        Theme::Dark => ChatPalette {
            user_bg: "#2B3036", agent_bg: "#1E1E1E", inline_bg: "#3B4148", inline_fg: "#F0F0F0",
            code_bg: "#141414", code_fg: "#9CDCFE", heading_fg: "#F5F5F5", link_fg: "#6EA8FE", role_fg: "#AAAAAA",
        },
        Theme::System | Theme::Light => ChatPalette {
            user_bg: "#EEF2F7", agent_bg: "#FFFFFF", inline_bg: "#FFF1D6", inline_fg: "#1f1f1f",
            code_bg: "#FFFFFF", code_fg: "#005CC5", heading_fg: "#1f1f1f", link_fg: "#0969DA", role_fg: "#6B6B6B",
        },
    }
}

thread_local! {
    static CHAT_THEME: std::cell::Cell<Theme> = const { std::cell::Cell::new(Theme::System) };
    static CHAT_BUFFERS: RefCell<Vec<gtk::TextBuffer>> = const { RefCell::new(Vec::new()) };
}

fn current_chat_palette() -> ChatPalette {
    CHAT_THEME.with(|theme| chat_palette(theme.get()))
}

fn register_chat_buffer(buffer: &gtk::TextBuffer) {
    CHAT_BUFFERS.with(|buffers| {
        let mut buffers = buffers.borrow_mut();
        if !buffers.iter().any(|existing| existing == buffer) { buffers.push(buffer.clone()); }
    });
}

fn apply_chat_palette(theme: Theme) {
    CHAT_THEME.with(|current| current.set(theme));
    let palette = chat_palette(theme);
    CHAT_BUFFERS.with(|buffers| {
        for buffer in buffers.borrow().iter() {
            let tags = buffer.tag_table();
            for (name, key, value) in [
                ("user-body", "paragraph-background", palette.user_bg),
                ("assistant-body", "paragraph-background", palette.agent_bg),
                ("md-inline-code", "background", palette.inline_bg),
                ("md-inline-code", "foreground", palette.inline_fg),
                ("md-code", "background", palette.code_bg),
                ("md-code", "foreground", palette.code_fg),
                ("md-h1", "foreground", palette.heading_fg),
                ("md-h2", "foreground", palette.heading_fg),
                ("md-h3", "foreground", palette.heading_fg),
                ("md-link", "foreground", palette.link_fg),
                ("role-label", "foreground", palette.role_fg),
            ] {
                if let Some(tag) = tags.lookup(name) { tag.set_property(key, &value); }
            }
        }
    });
}

fn theme_css(theme: Theme) -> Option<&'static str> {
    match theme {
        Theme::System | Theme::Light | Theme::Dark => None,
        Theme::SolarizedLight => Some("window, .background, headerbar { background-color: #F8E7B7; color: #586E75; } #chat-area, #chat-area scrolledwindow, #chat-area viewport { background-color: #F8E7B7; color: #586E75; } #chat-area textview, #chat-area textview text { background-color: #FFFFFF; } entry { background-color: #F6EFDC; color: #586E75; border-color: #93A1A1; } label.dim-label { color: #657B83; }"),
        Theme::Xterm => Some("window, .background { background-color: #000000; color: #E5E5E5; } headerbar { background-color: #111111; color: #F5F5F5; } #chat-area, #chat-area scrolledwindow, #chat-area viewport { background-color: #000000; color: #E5E5E5; } #chat-area textview, #chat-area textview text { background-color: #000000; } entry { background-color: #111111; color: #F5F5F5; border-color: #555555; } label.dim-label { color: #AAAAAA; }"),
        Theme::Sepia => Some("window { background-color: #f4ecd8; color: #3b2f2f; } headerbar { background-color: #e8dcc0; } textview, text { background-color: #f4ecd8; color: #3b2f2f; } entry { background-color: #fffaf0; color: #3b2f2f; }"),
    }
}

fn apply_theme(theme: Theme, provider: &Rc<RefCell<Option<gtk::CssProvider>>>) {
    apply_chat_palette(theme);
    let display = gtk::gdk::Display::default();
    if let Some(display) = &display {
        if let Some(old) = provider.borrow_mut().take() {
            gtk::style_context_remove_provider_for_display(display, &old);
        }
    }
    let manager = adw::StyleManager::default();
    match theme {
        Theme::System => { manager.set_color_scheme(adw::ColorScheme::Default); }
        Theme::Light | Theme::Sepia | Theme::SolarizedLight => { manager.set_color_scheme(adw::ColorScheme::ForceLight); }
        Theme::Dark | Theme::Xterm => { manager.set_color_scheme(adw::ColorScheme::ForceDark); }
    }
    if let (Some(css), Some(display)) = (theme_css(theme), display) {
        let css_provider = gtk::CssProvider::new();
        css_provider.load_from_data(css);
        gtk::style_context_add_provider_for_display(&display, &css_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        *provider.borrow_mut() = Some(css_provider);
    }
}

fn selected_session_ids(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) -> Vec<String> {
    let selected: Vec<String> = state.borrow().selected.iter().cloned().collect();
    if !selected.is_empty() { return selected; }
    let selected_rows: Vec<String> = list.selected_rows().iter().map(|row| row.widget_name().to_string()).collect();
    if !selected_rows.is_empty() { return selected_rows; }
    state.borrow().session.iter().cloned().collect()
}

fn fill_mcp(list: &gtk::ListBox, servers: &[Arc<McpServer>], failures: &[McpFailure]) {
    while let Some(child) = list.first_child() { list.remove(&child); }
    for server in servers {
        let frame = gtk::Frame::new(None);
        frame.add_css_class("card");
        frame.set_margin_top(8); frame.set_margin_bottom(8); frame.set_margin_start(12); frame.set_margin_end(12);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.set_margin_top(12); content.set_margin_bottom(12); content.set_margin_start(14); content.set_margin_end(14);
        let title = gtk::Label::new(Some(&server.name)); title.set_xalign(0.0); title.add_css_class("title-3"); content.append(&title);
        let transport = gtk::Label::new(Some(server.transport_name())); transport.set_xalign(0.0); transport.add_css_class("dim-label"); content.append(&transport);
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

fn show_preview(parent: &impl IsA<gtk::Window>, path: std::path::PathBuf) {
    let title = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let panel = adw::Window::builder().title(&title).transient_for(parent).default_width(800).default_height(600).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    let ext = path.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    if ["png", "jpg", "jpeg", "gif", "webp"].contains(&ext.as_str()) {
        let picture = gtk::Picture::for_filename(&path);
        picture.set_can_shrink(true);
        toolbar.set_content(Some(&picture));
    } else {
        let view = gtk::TextView::new();
        view.set_monospace(true);
        if let Ok(text) = std::fs::read_to_string(&path) { view.buffer().set_text(&text); }
        let save = gtk::Button::with_label("Save");
        save.add_css_class("suggested-action");
        let path_save = path.clone(); let view_save = view.clone();
        save.connect_clicked(move |_| {
            let buffer = view_save.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let _ = std::fs::write(&path_save, text.as_str());
        });
        let boxed = gtk::Box::new(gtk::Orientation::Vertical, 0);
        boxed.append(&save);
        boxed.append(&gtk::ScrolledWindow::builder().child(&view).vexpand(true).build());
        toolbar.set_content(Some(&boxed));
    }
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

    let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
    copy.add_css_class("flat");
    copy.set_tooltip_text(Some("Copy response"));
    let text_copy = content.to_string();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&text_copy); }
    });
    row.append(&copy);

    let message_id = format!("{session}:{message_index}");
    let up = gtk::Button::with_label("👍");
    up.add_css_class("flat");
    up.set_tooltip_text(Some("Good response"));
    let state_up = state.clone(); let status_up = status.clone(); let session_up = session.to_string(); let id_up = message_id.clone();
    up.connect_clicked(move |button| {
        let data = state_up.borrow().data.clone();
        let _ = feedback::append(&data, &FeedbackEntry::new(session_up.clone(), id_up.clone(), 1, None));
        button.add_css_class("accent");
        status_up.set_text("Feedback saved");
    });
    row.append(&up);

    let down = gtk::Button::with_label("👎");
    down.add_css_class("flat");
    down.set_tooltip_text(Some("Bad response"));
    let state_down = state.clone(); let status_down = status.clone(); let session_down = session.to_string(); let id_down = message_id.clone(); let window_down = window.clone();
    down.connect_clicked(move |button| {
        let state_reason = state_down.clone();
        let data = state_reason.borrow().data.clone();
        let session_reason = session_down.clone(); let id_reason = id_down.clone(); let status_reason = status_down.clone();
        prompt_name(&window_down, "What was wrong?", "", move |reason| {
            let reason = reason.trim().to_string();
            let _ = feedback::append(&data, &FeedbackEntry::new(session_reason.clone(), id_reason.clone(), -1, (!reason.is_empty()).then_some(reason)));
            status_reason.set_text("Feedback saved");
        });
        button.add_css_class("accent");
    });
    row.append(&down);

    let branch = gtk::Button::with_label("Branch");
    branch.add_css_class("flat");
    branch.set_tooltip_text(Some("Branch from this response"));
    let state_branch = state.clone(); let list_branch = list.clone(); let status_branch = status.clone(); let session_branch = session.to_string();
    branch.connect_clicked(move |_| {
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

fn save_disabled_settings(state: &Rc<RefCell<AppState>>) {
    let (skills, plugins, path) = {
        let st = state.borrow();
        (st.disabled_skills.iter().cloned().collect::<Vec<_>>(), st.disabled_plugins.iter().cloned().collect::<Vec<_>>(), st.disabled_file.clone())
    };
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let _ = std::fs::write(path, serde_json::to_string_pretty(&serde_json::json!({"skills": skills, "plugins": plugins})).unwrap_or_default());
}

fn apply_font_settings(provider: &Rc<RefCell<Option<gtk::CssProvider>>>, file: &std::path::Path, family: &str, size: u32) {
    let size = size.clamp(10, 28);
    let family_css = if family == "System" { "inherit".to_string() } else { family.to_string() };
    let css = format!("* {{ font-family: {family_css}; font-size: {size}pt; }}");
    if let Some(display) = gtk::gdk::Display::default() {
        if let Some(old) = provider.borrow_mut().take() { gtk::style_context_remove_provider_for_display(&display, &old); }
        let css_provider = gtk::CssProvider::new();
        css_provider.load_from_data(&css);
        gtk::style_context_add_provider_for_display(&display, &css_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        *provider.borrow_mut() = Some(css_provider);
    }
    if let Some(parent) = file.parent() { let _ = std::fs::create_dir_all(parent); }
    let _ = std::fs::write(file, format!("{family}|{size}"));
}

fn export_session(parent: &impl IsA<gtk::Window>, runtime: &Runtime, data: &std::path::Path, id: &str, markdown: bool) {
    let session = match runtime.block_on(Session::open(data, id)) { Ok(session) => session, Err(_) => return };
    let messages = match runtime.block_on(session.load_messages()) { Ok(messages) => messages, Err(_) => return };
    let mut body = String::new();
    let mut title = "Chat".to_string();
    for message in &messages {
        if message.role == "system" { continue; }
        let role = if message.role == "assistant" { "Agent" } else { "You" };
        if title == "Chat" && message.role == "user" {
            if let Some(content) = &message.content { title = content.lines().next().unwrap_or("Chat").chars().take(60).collect(); }
        }
        body.push_str(&format!("{role}:\n{}\n\n", message.content.clone().unwrap_or_default()));
    }
    let content = if markdown { format!("# {title}\n\n{body}") } else { format!("{title}\n\n{body}") };
    let chooser = gtk::FileChooserNative::builder()
        .title(if markdown { "Export chat as Markdown" } else { "Export chat as text" })
        .transient_for(parent)
        .action(gtk::FileChooserAction::Save)
        .build();
    let suggested = format!("{}.{}", title.replace(['/', '\\'], "-"), if markdown { "md" } else { "txt" });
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
    let modelctl = home.join(".local/bin/local-harness-modelctl");
    if !modelctl.is_file() { return Err("local-harness-modelctl is not installed".to_string()); }
    let output = std::process::Command::new(modelctl).args(args).output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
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

fn main() -> anyhow::Result<()> {
    let runtime = Arc::new(Runtime::new()?);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let base = std::env::current_dir().unwrap_or_else(|_| home.clone());
    let data = home.join(".local/share/local-harness");
    let ws_list = runtime.block_on(workspaces::list(&data, &base)).unwrap_or_default();
    let home_ws = workspaces::home_workspace(&base);
    let (workspace_id, workspace) = ws_list.iter().find(|item| item.id == home_ws.id)
        .map(|item| (item.id.clone(), PathBuf::from(&item.path)))
        .unwrap_or((home_ws.id, PathBuf::from(&home_ws.path)));
    let mcp_path = home.join(".harness/mcp.json");
    let native_mcp = home.join(".harness/mcp-native.json");
    if let Ok(text) = std::fs::read_to_string(&mcp_path) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(servers) = value.get("servers").and_then(|value| value.as_array()) {
                let converted: Vec<serde_json::Value> = servers.iter().map(|server| {
                    if server.get("command").and_then(|value| value.as_str()) == Some("/usr/bin/flatpak-spawn") {
                        if let Some(args) = server.get("args").and_then(|value| value.as_array()) {
                            if let Some(host) = args.iter().position(|value| value.as_str() == Some("--host")) {
                                if let Some(binary) = args.get(host + 1).and_then(|value| value.as_str()) {
                                    let mut copy = server.clone();
                                    copy["command"] = serde_json::Value::String(binary.to_string());
                                    copy["args"] = serde_json::Value::Array(args.iter().skip(host + 2).cloned().collect());
                                    return copy;
                                }
                            }
                        }
                    }
                    server.clone()
                }).collect();
                let _ = std::fs::write(&native_mcp, serde_json::to_string_pretty(&serde_json::json!({"servers": converted})).unwrap_or_default());
            }
        }
    }
    let mcp_path = if native_mcp.is_file() { native_mcp } else { mcp_path };
    let loaded_mcp = if mcp_path.is_file() { runtime.block_on(mcp::load(&mcp_path)).ok() } else { None };
    let (mcp_servers, mcp_failures) = match loaded_mcp { Some(load) => (Arc::new(load.servers), load.failures), None => (Arc::new(Vec::new()), Vec::new()) };
    let tasks = runtime.block_on(automations::load(&data.join("automations.json"))).unwrap_or_default();
    let skills = agent::load_skills(&workspace);
    let plugins = Arc::new(plugins::load_installed().unwrap_or_default());
    let disabled_file = home.join(".config/local-harness/gtk-disabled.json");
    let disabled_value = std::fs::read_to_string(&disabled_file).ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let disabled_skills: HashSet<String> = disabled_value.get("skills").and_then(|value| value.as_array()).into_iter().flatten().filter_map(|value| value.as_str().map(str::to_string)).collect();
    let disabled_plugins: HashSet<String> = disabled_value.get("plugins").and_then(|value| value.as_array()).into_iter().flatten().filter_map(|value| value.as_str().map(str::to_string)).collect();
    let (tx, rx) = unbounded_channel();
    let state = Rc::new(RefCell::new(AppState {
        runtime, data, base: base.clone(), workspace, workspace_id, workspaces: ws_list, theme: Theme::System,
        endpoint: std::env::var("HARNESS_ENDPOINT").unwrap_or_else(|_| "http://127.0.0.1:8080".into()),
        model: std::env::var("HARNESS_MODEL").unwrap_or_else(|_| "Qwen3.5-9B-Q4_K_M".into()),
        session: None, sessions: Vec::new(), rx: Some(rx), tx, busy: false, tool_rows: Vec::new(), pending: None, approval_session: false, reasoning_row: None, response_start: None,
        mcp_path, mcp_servers, mcp_failures, tasks, search: String::new(), cancel: None, task: None, selected: HashSet::new(),
        plugins, skills, disabled_skills, disabled_plugins, disabled_file,
    }));
    {
        let (runtime, data) = { let st = state.borrow(); (st.runtime.clone(), st.data.clone()) };
        if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
            state.borrow_mut().sessions = sessions;
        }
    }

    let theme_file = home.join(".config/local-harness/gtk-theme");
    let initial_theme = std::fs::read_to_string(&theme_file).ok().and_then(|value| match value.trim() {
        "light" => Some(Theme::Light), "dark" => Some(Theme::Dark), "sepia" => Some(Theme::Sepia), "solarized" => Some(Theme::Xterm), "solarized-light" => Some(Theme::SolarizedLight), "xterm" => Some(Theme::Xterm), "system" => Some(Theme::System), _ => None,
    }).unwrap_or(Theme::System);
    state.borrow_mut().theme = initial_theme;
    let theme_provider: Rc<RefCell<Option<gtk::CssProvider>>> = Rc::new(RefCell::new(None));
    let font_provider: Rc<RefCell<Option<gtk::CssProvider>>> = Rc::new(RefCell::new(None));

    let app = adw::Application::builder().application_id("org.jonathonp3.LocalHarness.Gtk").build();
    app.connect_activate(move |app| {
        let window = adw::ApplicationWindow::builder().application(app).title("Local Harness GTK").default_width(1100).default_height(760).build();
        if let Some(display) = gtk::gdk::Display::default() {
            let provider = gtk::CssProvider::new();
            provider.load_from_data("button.action-blue { background-color: #3584e4; color: #ffffff; } button.action-blue:hover { background-color: #4a90e2; } window.settings-window { background-color: #ffffff; color: #202020; } .settings-page { background-color: #ffffff; } window.settings-window headerbar { background-color: #ffffff; color: #202020; border-bottom: 1px solid #e0e0e0; box-shadow: none; } window.settings-window headerbar label, window.settings-window headerbar button { color: #202020; } .settings-page label, .settings-page .title, .settings-page .subtitle, .settings-page .heading, .settings-page .dim-label { color: #202020; } .settings-page entry, .settings-page spinbutton, .settings-page button { color: #202020; } popover, popover.background, popover contents, popover list, popover row { background-color: #ffffff; color: #202020; } popover label, popover button { color: #202020; } frame.model-active { border: 2px solid #3584e4; border-radius: 10px; background-color: alpha(#3584e4, 0.12); } label.active-badge { background-color: #3584e4; color: #ffffff; border-radius: 6px; padding: 2px 6px; } expander.tool-card { background-color: #f7f7f7; border: 1px solid #e2e2e2; border-radius: 8px; padding: 4px 8px; margin: 4px 12px; } frame.file-card { background-color: #f7f7f7; border: 1px solid #e2e2e2; border-radius: 8px; } expander.analysis-complete { border-bottom: 1px solid #dddddd; margin: 4px 12px 8px 12px; }");
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        let active_panel: Rc<RefCell<Option<adw::Window>>> = Rc::new(RefCell::new(None));
        let header = adw::HeaderBar::new();
        let chat_title = gtk::Label::new(Some("New chat"));
        chat_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        chat_title.set_max_width_chars(32);
        chat_title.set_width_chars(32);
        chat_title.set_hexpand(false);
        chat_title.set_xalign(0.0);
        chat_title.set_halign(gtk::Align::Start);
        header.set_title_widget(Some(&chat_title));
        let sidebar_toggle = gtk::ToggleButton::new();
        sidebar_toggle.set_icon_name("sidebar-show-symbolic");
        sidebar_toggle.set_active(true);
        sidebar_toggle.set_tooltip_text(Some("Toggle chat sidebar (F9)"));
        header.pack_start(&sidebar_toggle);
        let workspace_label = gtk::Label::new(Some("Workspace"));
        workspace_label.add_css_class("dim-label");
        header.pack_start(&workspace_label);
        let workspace_combo = gtk::ComboBoxText::new();
        for item in &state.borrow().workspaces { workspace_combo.append(Some(&item.id), &item.name); }
        workspace_combo.set_active_id(Some(&state.borrow().workspace_id));
        header.pack_start(&workspace_combo);
        let add_workspace = gtk::Button::from_icon_name("folder-new-symbolic");
        add_workspace.set_tooltip_text(Some("New workspace"));
        header.pack_start(&add_workspace);
        let new_chat = gtk::Button::from_icon_name("list-add-symbolic");
        new_chat.set_tooltip_text(Some("New chat"));
        header.pack_start(&new_chat);
        let mcp_button = gtk::Button::with_label("MCP");
        let tasks_button = gtk::Button::with_label("Tasks");
        let files_button = gtk::Button::with_label("Files");
        let help_button = gtk::Button::with_label("Help");
        let models_button = gtk::Button::with_label("Models");
        let settings_button = gtk::Button::with_label("Settings");
        header.pack_end(&files_button);
        header.pack_end(&tasks_button);
        header.pack_end(&mcp_button);
        header.pack_end(&models_button);
        header.pack_end(&settings_button);
        header.pack_end(&help_button);


        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar.set_width_request(270);
        sidebar.set_size_request(270, -1);
        sidebar.set_hexpand(false);
        let heading = gtk::Label::new(Some("Chats"));
        heading.set_xalign(0.0);
        heading.set_margin_start(10);
        heading.set_margin_top(8);
        sidebar.append(&heading);
        let search = gtk::Entry::builder().placeholder_text("Search chats…").build();
        search.set_margin_start(8); search.set_margin_end(8); search.set_margin_bottom(4);
        sidebar.append(&search);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let select_all = gtk::Button::with_label("All");
        let rename_chat = gtk::Button::with_label("Rename");
        let pin_chat = gtk::Button::with_label("Pin");
        let delete_chat = gtk::Button::with_label("Delete");
        for button in [&select_all, &rename_chat, &pin_chat, &delete_chat] { button.add_css_class("flat"); actions.append(button); }
        sidebar.append(&actions);
        let session_list = gtk::ListBox::new();
        session_list.add_css_class("navigation-sidebar");
        session_list.set_selection_mode(gtk::SelectionMode::Multiple);
        let session_scroll = gtk::ScrolledWindow::builder().child(&session_list).vexpand(true).build();
        sidebar.append(&session_scroll);

        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
        main.set_widget_name("chat-area");
        let text = gtk::TextView::new();
        text.set_editable(false);
        text.set_hexpand(true);
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        text.set_top_margin(10);
        text.set_left_margin(12);
        text.set_right_margin(12);
        let text_scroll = gtk::ScrolledWindow::builder().child(&text).vexpand(true).hexpand(true).build();
        text_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        text_scroll.set_overlay_scrolling(false);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 0);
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
        let entry = sourceview5::View::new();
        entry.set_buffer(Some(&source_buffer));
        entry.set_hexpand(true);
        entry.set_extra_menu(Some(&spell_adapter.menu_model()));
        entry.insert_action_group("spelling", Some(&spell_adapter));
        entry.set_wrap_mode(gtk::WrapMode::WordChar);
        entry.set_hexpand(true);
        entry.set_size_request(-1, 52);
        entry.set_valign(gtk::Align::Start);
        entry.set_tooltip_text(Some("Ask the local model…"));
        let send = gtk::Button::with_label("Send");
        send.add_css_class("action-blue");
        let stop = gtk::Button::with_label("Stop");
        stop.add_css_class("action-blue");
        let emoji = gtk::MenuButton::new();
        emoji.set_label("Emoji");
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
        let spell = gtk::ToggleButton::with_label("Spell");
        spell.set_active(spell_available);
        if spell_available { spell.add_css_class("action-blue"); }
        if !spell_available { spell.set_sensitive(false); spell.set_tooltip_text(Some("No libspelling dictionary is available")); }
        send.set_valign(gtk::Align::Center);
        stop.set_valign(gtk::Align::Center);
        spell.set_valign(gtk::Align::Center);
        send.set_size_request(-1, 34);
        stop.set_size_request(-1, 34);
        spell.set_size_request(-1, 34);
        let status = gtk::Label::new(Some("ready"));
        status.set_xalign(0.0);
        status.set_margin_start(12);
        status.add_css_class("dim-label");
        let copy_chat = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy_chat.add_css_class("flat");
        copy_chat.set_tooltip_text(Some("Copy chat"));
        let text_copy = text.clone();
        copy_chat.connect_clicked(move |_| {
            let buffer = text_copy.buffer();
            let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
            if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&content); }
        });
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_margin_top(8); row.set_margin_bottom(8); row.set_margin_start(12); row.set_margin_end(12);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_valign(gtk::Align::Center);
        actions.append(&send); actions.append(&stop); actions.append(&emoji); actions.append(&spell); actions.append(&copy_chat);
        row.append(&entry); row.append(&actions);
        main.append(&text_scroll); main.append(&tools); main.append(&status); main.append(&row);

        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&sidebar));
        split.set_end_child(Some(&main));
        split.set_position(270);
        split.set_wide_handle(true);
        split.set_resize_start_child(true);
        split.set_shrink_start_child(false);
        let sidebar_toggle_pane = sidebar.clone();
        sidebar_toggle.connect_toggled(move |button| sidebar_toggle_pane.set_visible(button.is_active()));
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
            let export_md = gtk::Button::with_label("Export Markdown");
            let export_txt = gtk::Button::with_label("Export text");
            for button in [&rename, &pin, &delete, &export_md, &export_txt] { button.add_css_class("flat"); button.set_halign(gtk::Align::Start); menu.append(button); }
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
            let state_md = state_context_chat.clone(); let window_md = window_context_chat.clone(); let id_md = id.clone(); let pop_md = popover.clone();
            export_md.connect_clicked(move |_| { pop_md.popdown(); let (runtime, data) = { let st = state_md.borrow(); (st.runtime.clone(), st.data.clone()) }; export_session(&window_md, &runtime, &data, &id_md, true); });
            let state_txt = state_context_chat.clone(); let window_txt = window_context_chat.clone(); let id_txt = id.clone(); let pop_txt = popover.clone();
            export_txt.connect_clicked(move |_| { pop_txt.popdown(); let (runtime, data) = { let st = state_txt.borrow(); (st.runtime.clone(), st.data.clone()) }; export_session(&window_txt, &runtime, &data, &id_txt, false); });
            popover.popup();
        });
        session_list.add_controller(chat_context);

        let state_search = state.clone(); let list_search = session_list.clone();
        search.connect_changed(move |entry| {
            state_search.borrow_mut().search = entry.text().to_string();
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

        let state_ws = state.clone();
        let list_ws = session_list.clone();
        workspace_combo.connect_changed(move |combo| {
            let Some(id) = combo.active_id() else { return; };
            let mut st = state_ws.borrow_mut();
            if let Some((new_id, new_path)) = st.workspaces.iter().find(|item| item.id == id).map(|item| (item.id.clone(), item.path.clone())) {
                st.workspace_id = new_id;
                st.workspace = PathBuf::from(new_path);
                st.session = None;
            }
            drop(st);
            let (runtime, data) = { let st = state_ws.borrow(); (st.runtime.clone(), st.data.clone()) };
            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                state_ws.borrow_mut().sessions = sessions;
            }
            refresh_sessions(&state_ws, &list_ws);
        });

        let state_add_ws = state.clone();
        let combo_add_ws = workspace_combo.clone();
        let list_add_ws = session_list.clone();
        let window_add_ws = window.clone();
        add_workspace.connect_clicked(move |_| {
            let state_prompt = state_add_ws.clone();
            let combo_prompt = combo_add_ws.clone();
            let list_prompt = list_add_ws.clone();
            prompt_name(&window_add_ws, "New workspace", "", move |name| {
                if name.trim().is_empty() { return; }
                let (runtime, data, base) = { let st = state_prompt.borrow(); (st.runtime.clone(), st.data.clone(), st.base.clone()) };
                if let Ok(workspace) = runtime.block_on(workspaces::create(&data, &base, &name, "")) {
                    let mut st = state_prompt.borrow_mut();
                    st.workspaces.push(workspace.clone());
                    st.workspace_id = workspace.id.clone();
                    st.workspace = PathBuf::from(&workspace.path);
                    st.session = None;
                    drop(st);
                    combo_prompt.append(Some(&workspace.id), &workspace.name);
                    combo_prompt.set_active_id(Some(&workspace.id));
                    if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                        state_prompt.borrow_mut().sessions = sessions;
                    }
                    refresh_sessions(&state_prompt, &list_prompt);
                }
            });
        });

        let state_open = state.clone();
        let text_open = text.clone();
        let title_open = chat_title.clone();
        let scroll_open = text_scroll.clone();
        let list_open = session_list.clone();
        let tools_open = tools.clone();
        let window_open = window.clone();
        let status_open = status.clone();
        session_list.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            let (runtime, data, title) = { let st = state_open.borrow(); (st.runtime.clone(), st.data.clone(), st.sessions.iter().find(|item| item.id == id).map(|item| item.title.clone()).unwrap_or_else(|| "Chat".into())) };
            title_open.set_text(&title);
            if let Ok(session) = runtime.block_on(Session::open(&data, &id)) {
                if let Ok(history) = runtime.block_on(session.load_messages()) {
                    text_open.buffer().set_text("");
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
                            let label = gtk::Label::new(Some(&content));
                            label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
                            let expander = gtk::Expander::new(Some("Tool output"));
                            expander.add_css_class("tool-card");
                            expander.set_child(Some(&label));
                            expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
                            tools_open.append(&expander);
                            continue;
                        }
                        let role = if message.role == "assistant" { "Agent" } else if message.role == "user" { "You" } else { continue };
                        if role != last_role { append_role(&text_open, role); last_role = role; }
                        if role == "Agent" {
                            append_markdown(&text_open, &format!("{content}\n"));
                            if action_after[message_index] {
                                add_message_actions(&text_open, &window_open, &id, message_index, &content, &state_open, &list_open, &status_open);
                            }
                        } else {
                            append_tagged(&text_open, &format!("{content}\n"), "user-body");
                        }
                    }
                }
                state_open.borrow_mut().session = Some(id);
            }
            scroll_open.hadjustment().set_value(0.0);
            list_open.unselect_all();
        });

        let state_send = state.clone();
        let text_send = text.clone();
        let title_send = chat_title.clone();
        let scroll_send = text_scroll.clone();
        let status_send = status.clone();
        let entry_send = entry.clone();
        let tools_send = tools.clone();
        let session_list_send = session_list.clone();
        send.connect_clicked(move |_| {
            let prompt = input_text(&entry_send);
            if prompt.trim().is_empty() { return; }
            let mut st = state_send.borrow_mut();
            if st.busy { return; }
            input_clear(&entry_send);
            if title_send.text() == "New chat" { title_send.set_text(&prompt.chars().take(60).collect::<String>()); }
            st.busy = true;
            status_send.set_text("thinking…");
            append_role(&text_send, "You");
            append_tagged(&text_send, &format!("{prompt}\n"), "user-body");
            append_role(&text_send, "Agent");
            let response_mark = text_send.buffer().create_mark(None, &text_send.buffer().end_iter(), true);
            st.response_start = Some(response_mark);
            scroll_send.hadjustment().set_value(0.0);
            let endpoint = st.endpoint.clone(); let model = st.model.clone(); let workspace = st.workspace.clone(); let data = st.data.clone();
            let session_id = st.session.clone();
            let mcp_servers = st.mcp_servers.clone();
            let plugins = st.plugins.clone();
            let disabled_skills: Vec<String> = st.disabled_skills.iter().cloned().collect();
            let disabled_plugins: Vec<String> = st.disabled_plugins.iter().cloned().collect();
            let cancel = Arc::new(AtomicBool::new(false));
            st.cancel = Some(cancel.clone());
            let (tx, rx) = unbounded_channel(); st.tx = tx.clone(); st.rx = Some(rx);
            let rt = st.runtime.clone();
            let handle = rt.spawn(async move {
                let (session, history) = match session_id {
                    Some(id) => match Session::open(&data, &id).await {
                        Ok(session) => match session.load_messages().await { Ok(history) => (session, history), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
                        Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; }
                    },
                    None => match Session::create(&data, &model).await { Ok(session) => (session, Vec::new()), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
                };
                let config = Config {
                    endpoint, model: model.clone(), api_key: None, remote: false, workspace, data_dir: data,
                    max_steps: 12, max_tokens: 512, temperature: 0.0, policy: ToolPolicy::Full,
                    plugins: plugins, mcp: mcp_servers, scopes: ToolScopes { allow: Vec::new(), deny: Vec::new() },
                    approver: Arc::new(UiApprover(tx.clone())), dry_run: false, think: false, reasoning_effort: None,
                    disabled_skills: disabled_skills, disabled_plugins: disabled_plugins,
                    governor: Governor::new(ModelInfo { model, n_ctx: 16_384, slots: 1 }, 16_384, 512),
                    cancel: Some(cancel), depth: 0, max_depth: 0, max_children: 0, web: false, allow_downloads: false,
                    hide_tool_result_get: true, automation_mode: false,
                };
                let mut sink = Sink(tx.clone());
                if let Err(error) = agent::run(config, &session, &prompt, history, &mut sink).await {
                    let _ = tx.send(UiEvent::Error(format!("{error:#}")));
                }
            });
            st.task = Some(handle);
            drop(st);
            let _ = tools_send;
            let _ = session_list_send;
        });

        let spell_toggle_adapter = spell_adapter.clone();
        let spell_toggle_button = spell.clone();
        spell.connect_toggled(move |button| {
            spell_toggle_adapter.set_enabled(button.is_active());
            if button.is_active() { spell_toggle_button.add_css_class("action-blue"); } else { spell_toggle_button.remove_css_class("action-blue"); }
        });

        let context = gtk::GestureClick::new();
        context.set_button(3);
        context.set_propagation_phase(gtk::PropagationPhase::Capture);
        let context_entry = entry.clone();
        let context_buffer = source_buffer.clone();
        let context_adapter = spell_adapter.clone();
        context.connect_pressed(move |_, _, x, y| {
            if let Some(iter) = context_entry.iter_at_location(x as i32, y as i32) {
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
            if has_text && input_changed_available { input_changed_button.add_css_class("action-blue"); }
            else { input_changed_button.remove_css_class("action-blue"); }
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
        stop.connect_clicked(move |_| {
            let mut st = state_stop.borrow_mut();
            if let Some(cancel) = &st.cancel { cancel.store(true, Ordering::Relaxed); }
            if let Some(task) = st.task.take() { task.abort(); }
            if let Some(mark) = st.response_start.take() { render_markdown_response(&text_stop, &mark); }
            st.busy = false;
            st.cancel = None;
            st.approval_session = false;
            status_stop.set_text("stopped");
        });

        let state_poll = state.clone();
        let text_poll = text.clone();
        let status_poll = status.clone();
        let tools_poll = tools.clone();
        let window_poll = window.clone();
        let session_list_poll = session_list.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            let mut st = state_poll.borrow_mut();
            let mut events = Vec::new();
            if let Some(rx) = &mut st.rx { while let Ok(event) = rx.try_recv() { events.push(event); } }
            for event in events {
                match event {
                    UiEvent::Session(id) => { st.session = Some(id); }
                    UiEvent::Token(text) => append(&text_poll, &text),
                    UiEvent::Reasoning(text) => {
                        if let Some((_, label)) = &st.reasoning_row {
                            let mut current = label.text().to_string();
                            current.push_str(&text);
                            label.set_text(&current);
                        } else {
                            let label = gtk::Label::new(Some(&text));
                            label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
                            let expander = gtk::Expander::new(Some("Thinking…"));
                            expander.set_expanded(true);
                            expander.set_child(Some(&label));
                            expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
                            tools_poll.append(&expander);
                            st.reasoning_row = Some((expander, label));
                        }
                    }
                    UiEvent::ToolCall { name, arguments } => {
                        let args = gtk::Label::new(Some(&arguments));
                        args.set_xalign(0.0); args.set_wrap(true); args.set_selectable(true);
                        let result = gtk::Label::new(Some(""));
                        result.set_xalign(0.0); result.set_wrap(true); result.set_selectable(true);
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
                                let icon = gtk::Image::from_icon_name("text-x-generic-symbolic");
                                let title = gtk::Label::new(Some(&filename)); title.set_xalign(0.0); title.set_hexpand(true); title.set_selectable(true);
                                let copy = gtk::Button::from_icon_name("edit-copy-symbolic"); copy.add_css_class("flat"); copy.set_tooltip_text(Some("Copy path"));
                                let path_copy = path.clone();
                                copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&path_copy); } });
                                let open = gtk::Button::with_label("Open"); open.add_css_class("flat");
                                let path_open = path.clone();
                                open.connect_clicked(move |_| { let _ = std::process::Command::new("xdg-open").arg(&path_open).spawn(); });
                                header.append(&icon); header.append(&title); header.append(&stats); header.append(&copy); header.append(&open);
                                let details = gtk::Expander::new(Some("Details"));
                                let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
                                detail_box.append(&args); detail_box.append(&result);
                                details.set_child(Some(&detail_box));
                                let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                                body.set_margin_top(8); body.set_margin_bottom(8); body.set_margin_start(10); body.set_margin_end(10);
                                body.append(&header); body.append(&details);
                                let frame = gtk::Frame::new(None); frame.add_css_class("file-card"); frame.set_child(Some(&body));
                                frame.set_margin_start(12); frame.set_margin_end(12); frame.set_margin_bottom(4);
                                tools_poll.append(&frame);
                                st.tool_rows.push(ToolRow { args, result, file: Some(FileCard { stats, path }) });
                            }
                        } else {
                            let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
                            content.append(&args); content.append(&result);
                            let expander = gtk::Expander::new(Some(&format!("Tool: {name}")));
                            expander.add_css_class("tool-card");
                            expander.set_child(Some(&content));
                            expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
                            tools_poll.append(&expander);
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
                            append(&text_poll, &format!("\n[auto-approved: {}]\n", request.name));
                        } else {
                            let dialog = adw::MessageDialog::new(Some(&window_poll), Some("Approval required"), Some(&format!("{} {}\n\n{}", request.name, request.arguments, request.reason)));
                            dialog.add_response("deny", "Deny");
                            dialog.add_response("session", "Until done");
                            dialog.add_response("approve", "Approve");
                            dialog.set_default_response(Some("session"));
                            dialog.set_response_appearance("session", adw::ResponseAppearance::Suggested);
                            dialog.set_response_appearance("deny", adw::ResponseAppearance::Destructive);
                            let pending = Rc::new(RefCell::new(Some((request, responder))));
                            let pending_click = pending.clone();
                            let state_approval = state_poll.clone();
                            dialog.connect_response(None, move |_, response| {
                                let approved = response == "approve" || response == "session";
                                if response == "session" { state_approval.borrow_mut().approval_session = true; }
                                if let Some((_, responder)) = pending_click.borrow_mut().take() { let _ = responder.send(approved); }
                            });
                            dialog.present();
                        }
                    }
                    UiEvent::Done => {
                        let response = if let Some(mark) = st.response_start.take() {
                            let buffer = text_poll.buffer();
                            let start = buffer.iter_at_mark(&mark);
                            let end = buffer.end_iter();
                            let content = buffer.text(&start, &end, false).to_string();
                            render_markdown_response(&text_poll, &mark);
                            Some(content)
                        } else { None };
                        if let Some((expander, _)) = st.reasoning_row.take() {
                            expander.set_label(Some("Analysis completed"));
                            expander.set_expanded(false);
                            expander.add_css_class("analysis-complete");
                        }
                        let session = st.session.clone();
                        st.busy = false; st.cancel = None; st.task = None; st.approval_session = false; status_poll.set_text("ready");
                        if let (Some(session), Some(content)) = (session, response) {
                            add_message_actions(&text_poll, &window_poll, &session, usize::MAX, &content, &state_poll, &session_list_poll, &status_poll);
                        }
                    }
                    UiEvent::Error(error) => { st.busy = false; st.task = None; st.approval_session = false; status_poll.set_text(&error); append(&text_poll, &format!("\nError: {error}\n")); }
                }
            }
            drop(st);
            let (runtime, data) = { let st = state_poll.borrow(); (st.runtime.clone(), st.data.clone()) };
            if let Ok((sessions, _)) = runtime.block_on(session::list_sessions(&data)) {
                if sessions.len() != state_poll.borrow().sessions.len() { state_poll.borrow_mut().sessions = sessions.clone(); refresh_sessions(&state_poll, &session_list_poll); }
            }
            gtk::glib::ControlFlow::Continue
        });

        let state_new = state.clone();
        let text_new = text.clone();
        let title_new = chat_title.clone();
        let list_new = session_list.clone();
        new_chat.connect_clicked(move |_| {
            state_new.borrow_mut().session = None;
            state_new.borrow_mut().approval_session = false;
            state_new.borrow_mut().response_start = None;
            text_new.buffer().set_text("");
            title_new.set_text("New chat");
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
                fill_mcp(&list, &st.mcp_servers, &st.mcp_failures);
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
                    fill_mcp(&list_reload, &st.mcp_servers, &st.mcp_failures);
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
                "Local Harness GTK\n\nVersion 0.1.0\nData: {}\nWorkspace: {}\nModel: {}\nEndpoint: {}\nMCP servers: {}\nTasks: {}\n\nTroubleshooting\n\n• Local model not responding: check that the llama.cpp server is running at the endpoint above.\n• MCP tool errors: open MCP and use Reload; verify host binaries exist.\n• Flatpak file access: the app needs home filesystem access.\n• Theme looks wrong: switch Theme → System, then choose a theme.\n\nMCP failures:\n{}\n",
                st.data.display(), st.workspace.display(), st.model, st.endpoint, st.mcp_servers.len(), st.tasks.len(), if failures.is_empty() { "none".to_string() } else { failures }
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
            let selected_path = std::fs::read_to_string(std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default().join(".config/local-harness/selected-model.json")).ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|value| value.get("path").and_then(|path| path.as_str()).map(str::to_string));
            let mut models = Vec::new();
            let mut vocab = Vec::new();
            for entry in std::fs::read_dir(&models_dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("gguf") { continue; }
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                if name.starts_with("mmproj") { continue; }
                if name.starts_with("ggml-vocab") || name.contains("vocab") { vocab.push(path); } else { models.push(path); }
            }
            models.sort(); vocab.sort();
            for (heading, files, selectable) in [("Installed models", models, true), ("Vocabulary files", vocab, false)] {
                if files.is_empty() { continue; }
                let label = gtk::Label::new(Some(heading)); label.set_xalign(0.0); label.add_css_class("title-3"); label.set_margin_start(8); label.set_margin_top(10); label.set_margin_bottom(4); list.append(&label);
                for path in files {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let size = std::fs::metadata(&path).map(|meta| format!("{:.1} GB", meta.len() as f64 / 1_073_741_824.0)).unwrap_or_else(|_| "unknown size".into());
                    let stem = path.file_stem().map(|value| value.to_string_lossy().to_string()).unwrap_or_default();
                    let path_string = path.to_string_lossy().to_string();
                    let active = match selected_path.as_deref() {
                        Some(selected) => selected == path_string.as_str(),
                        None => stem == current_model,
                    };
                    let frame = gtk::Frame::new(None); frame.add_css_class("card");
                    if active { frame.add_css_class("model-active"); } frame.set_margin_start(8); frame.set_margin_end(8); frame.set_margin_top(4); frame.set_margin_bottom(4);
                    let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.set_margin_top(10); content.set_margin_bottom(10); content.set_margin_start(12); content.set_margin_end(12);
                    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let title = gtk::Label::new(Some(&name)); title.set_xalign(0.0); title.set_selectable(true); title.add_css_class("heading"); title_row.append(&title);
                    if active { let badge = gtk::Label::new(Some("ACTIVE")); badge.add_css_class("active-badge"); badge.add_css_class("caption"); title_row.append(&badge); }
                    content.append(&title_row);
                    let meta = gtk::Label::new(Some(&format!("{size} · {}", path.display()))); meta.set_xalign(0.0); meta.set_wrap(true); meta.set_selectable(true); meta.add_css_class("dim-label"); content.append(&meta);
                    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                    let copy = gtk::Button::with_label("Copy name");
                    let name_copy = name.clone();
                    copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&name_copy); } });
                    controls.append(&copy);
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
                                Some("llama-server is restarting. This can take up to two minutes while the new model loads."),
                            );
                            wait_dialog.add_response("close", "Close");
                            wait_dialog.present();
                            let wait_auto_close = wait_dialog.clone();
                            gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(8), move || wait_auto_close.close());
                            let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("."));
                            let alias = path_use.file_stem().unwrap_or_default().to_string_lossy().to_string();
                            status_use.set_text(&format!("Switching to {alias}… waiting for llama-server"));
                            let modelctl = home.join(".local/bin/local-harness-modelctl");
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
                    let delete_button = gtk::Button::with_label("Delete"); controls.append(&delete_button);
                    content.append(&controls); frame.set_child(Some(&content)); list.append(&frame);
                    let path_delete = path.clone(); let frame_delete = frame.clone(); let list_delete = list.clone();
                    delete_button.connect_clicked(move |_| { let _ = std::fs::remove_file(&path_delete); list_delete.remove(&frame_delete); });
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
        let font_file = home.join(".config/local-harness/gtk-font");
        settings_button.connect_clicked(move |_| {
            if let Some(old) = active_settings.borrow_mut().take() { old.close(); }
            let st = state_settings.borrow();
            let panel = adw::Window::builder().title("Settings").transient_for(&window_settings).default_width(700).default_height(720).build();
            panel.add_css_class("settings-window");
            let toolbar = adw::ToolbarView::new();
            toolbar.add_top_bar(&adw::HeaderBar::new());
            let page = adw::PreferencesPage::new();
            page.add_css_class("settings-page");

            let appearance = adw::PreferencesGroup::new();
            appearance.set_title("Appearance");
            let theme_model = gtk::StringList::new(&["System", "Light", "Dark", "Sepia", "Solarized Light (Golden Sand)", "Xterm"]);
            let theme_row = adw::ComboRow::new();
            theme_row.set_title("Theme");
            theme_row.set_model(Some(&theme_model));
            let theme_index = match st.theme { Theme::System => 0, Theme::Light => 1, Theme::Dark => 2, Theme::Sepia => 3, Theme::SolarizedLight => 4, Theme::Xterm => 5 };
            theme_row.set_selected(theme_index);
            let provider_theme = provider_settings.clone();
            let file_theme = file_settings.clone();
            let state_theme = state_settings.clone();
            theme_row.connect_selected_notify(move |row| {
                let (theme, key) = match row.selected() {
                    1 => (Theme::Light, "light"), 2 => (Theme::Dark, "dark"), 3 => (Theme::Sepia, "sepia"),
                    4 => (Theme::SolarizedLight, "solarized-light"), 5 => (Theme::Xterm, "xterm"), _ => (Theme::System, "system"),
                };
                state_theme.borrow_mut().theme = theme;
                apply_theme(theme, &provider_theme);
                if let Some(parent) = file_theme.parent() { let _ = std::fs::create_dir_all(parent); }
                let _ = std::fs::write(&file_theme, key);
            });
            appearance.add(&theme_row);

            let font_model = gtk::StringList::new(&["System", "Sans", "Serif", "Monospace"]);
            let font_row = adw::ComboRow::new();
            font_row.set_title("Font");
            font_row.set_model(Some(&font_model));
            let size_spin = gtk::SpinButton::with_range(10.0, 28.0, 1.0);
            size_spin.set_value(12.0);
            size_spin.set_valign(gtk::Align::Center);
            let size_row = adw::ActionRow::new();
            size_row.set_title("Text size");
            size_row.add_suffix(&size_spin);
            let provider_font = font_settings.clone();
            let file_font = font_file.clone();
            let font_provider_apply = provider_font.clone();
            let font_file_apply = file_font.clone();
            let font_row_clone = font_row.clone();
            size_spin.connect_value_changed(move |spin| {
                let family = match font_row_clone.selected() { 1 => "Sans", 2 => "Serif", 3 => "Monospace", _ => "System" };
                apply_font_settings(&font_provider_apply, &font_file_apply, family, spin.value().round() as u32);
            });
            let provider_font = font_settings.clone();
            let file_font = font_file.clone();
            let size_spin_clone = size_spin.clone();
            font_row.connect_selected_notify(move |row| {
                let family = match row.selected() { 1 => "Sans", 2 => "Serif", 3 => "Monospace", _ => "System" };
                apply_font_settings(&provider_font, &file_font, family, size_spin_clone.value().round() as u32);
            });
            appearance.add(&font_row);
            appearance.add(&size_row);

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

            let diagnostics_group = adw::PreferencesGroup::new();
            diagnostics_group.set_title("Diagnostics");
            for (title, subtitle) in [
                ("Endpoint", st.endpoint.clone()),
                ("Model", st.model.clone()),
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
            for (title, subtitle) in [
                ("Chat does not respond", "Check that llama-server is running on the configured endpoint."),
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

            let about_group = adw::PreferencesGroup::new();
            about_group.set_title("About");
            let about = adw::ActionRow::new();
            about.set_title("Local Harness GTK");
            let about_text = format!("Version {}\nApplication ID: org.jonathonp3.LocalHarness.Gtk", env!("CARGO_PKG_VERSION"));
            about.set_subtitle(&about_text);
            about.set_subtitle_selectable(true);
            about.add_suffix(&copy_button(&about_text));
            about_group.add(&about);
            page.add(&about_group);

            toolbar.set_content(Some(&page));
            panel.set_content(Some(&toolbar));
            *active_settings.borrow_mut() = Some(panel.clone());
            panel.present();
        });

        apply_theme(initial_theme, &theme_provider);
        window.present();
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
    app.run();
    Ok(())
}
