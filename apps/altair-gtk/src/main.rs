use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use base64::Engine;
use gtk4 as gtk;
use harness_engine::agent::{run_with_images, Config, EventSink};
use harness_engine::approval::{ApprovalRequest, Approver};
use harness_engine::feedback::{self, FeedbackEntry};
use harness_engine::governor::{Governor, ModelInfo};
use harness_engine::plugins::{self, Plugin};
use harness_engine::provider_manager::{self, ManagedModel, ManagedProvider};
use harness_engine::providers;
use harness_engine::registry::{self, Profile};
use harness_engine::session::{self, Session, SessionIndex, SessionMeta, SessionSummary};
use harness_engine::tools::{ToolPolicy, ToolScopes};
use harness_engine::workspaces::{self, Workspace};
use harness_gtk::view::{ChatPalette as SharedPalette, ChatView, ToolCard, WorkDetail};
use libadwaita as adw;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

enum UiEvent {
    Session(String),
    Token(String),
    Reasoning(String),
    ToolCall {
        name: String,
        arguments: String,
    },
    ToolResult(String),
    Approval {
        request: ApprovalRequest,
        responder: oneshot::Sender<bool>,
    },
    Usage {
        prompt: u64,
        completion: u64,
        cached: u64,
    },
    Done,
    Error(String),
}

struct Sink(UnboundedSender<UiEvent>);
impl EventSink for Sink {
    fn session(&mut self, id: &str) {
        let _ = self.0.send(UiEvent::Session(id.to_string()));
    }
    fn token(&mut self, text: &str) {
        let _ = self.0.send(UiEvent::Token(text.to_string()));
    }
    fn reasoning(&mut self, text: &str) {
        let _ = self.0.send(UiEvent::Reasoning(text.to_string()));
    }
    fn tool_call(&mut self, name: &str, arguments: &str) {
        let _ = self.0.send(UiEvent::ToolCall {
            name: name.to_string(),
            arguments: arguments.to_string(),
        });
    }
    fn tool_result(&mut self, result: &str) {
        let _ = self.0.send(UiEvent::ToolResult(result.to_string()));
    }
    fn usage(&mut self, prompt: u64, completion: u64, cached: u64) {
        let _ = self.0.send(UiEvent::Usage {
            prompt,
            completion,
            cached,
        });
    }
    fn finish(&mut self) {
        let _ = self.0.send(UiEvent::Done);
    }
}

struct UiApprover(UnboundedSender<UiEvent>);
#[async_trait::async_trait]
impl Approver for UiApprover {
    async fn approve(&self, request: &ApprovalRequest) -> bool {
        let (responder, receiver) = oneshot::channel();
        if self
            .0
            .send(UiEvent::Approval {
                request: request.clone(),
                responder,
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }
}

struct ProfileEntry {
    name: String,
    profile: Profile,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Theme {
    #[default]
    System,
    Light,
    Dark,
    GoldenSand,
    Dracula,
    Nord,
    CatppuccinFrappe,
    Everblush,
    Horizon,
    IrBlack,
    Xterm,
    Custom,
}

/// Prefix that marks a saved theme value as a custom scheme id.
const CUSTOM_PREFIX: &str = "custom:";
/// Sentinel id for the "All workspaces" entry in the workspace picker. It is
/// never a real workspace: it only relaxes the chat-list filter and is skipped
/// when a new chat is tagged with the workspace it ran in.
const ALL_WORKSPACES: &str = "all";

/// Split a saved theme value into the built-in theme and, when the value names
/// a custom scheme, the scheme id. Keeping the id beside the enum rather than
/// inside it means `Theme` stays `Copy` and every existing match still works.
fn parse_theme_value(value: Option<&str>) -> (Theme, Option<String>) {
    let raw = value.unwrap_or("system");
    if let Some(id) = raw.strip_prefix(CUSTOM_PREFIX) {
        if !id.is_empty() {
            return (Theme::Custom, Some(id.to_string()));
        }
    }
    (parse_theme(Some(raw)), None)
}

fn parse_theme(value: Option<&str>) -> Theme {
    match value.unwrap_or("system") {
        "light" => Theme::Light,
        "dark" => Theme::Dark,
        "golden-sand" => Theme::GoldenSand,
        "dracula" => Theme::Dracula,
        "nord" => Theme::Nord,
        "catppuccin-frappe" => Theme::CatppuccinFrappe,
        "everblush" => Theme::Everblush,
        "horizon" => Theme::Horizon,
        "ir-black" => Theme::IrBlack,
        "xterm" => Theme::Xterm,
        "custom" => Theme::Custom,
        _ => Theme::System,
    }
}

fn theme_key(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
        Theme::GoldenSand => "golden-sand",
        Theme::Dracula => "dracula",
        Theme::Nord => "nord",
        Theme::CatppuccinFrappe => "catppuccin-frappe",
        Theme::Everblush => "everblush",
        Theme::Horizon => "horizon",
        Theme::IrBlack => "ir-black",
        Theme::Xterm => "xterm",
        Theme::Custom => "custom",
    }
}

fn theme_css(theme: Theme) -> Option<&'static str> {
    match theme {
        Theme::System | Theme::Light | Theme::Dark => None,
        Theme::GoldenSand => Some("window, .background, headerbar { background-color:#F8E7B7; color:#586E75; } textview, text { background-color:#FFFFFF; color:#586E75; } entry { background-color:#F6EFDC; color:#586E75; border-color:#93A1A1; } label.dim-label { color:#657B83; } scrollbar slider { background-color:#93A1A1; min-width:10px; min-height:32px; border-radius:6px; } scrollbar trough { background-color:#EDE3C8; min-width:12px; }"),
        Theme::Dracula => Some("window, .background { background-color:#282A36; color:#F8F8F2; } headerbar { background-color:#21222C; color:#F8F8F2; } textview, text { background-color:#282A36; color:#F8F8F2; } entry { background-color:#1E1F29; color:#F8F8F2; border-color:#6272A4; }"),
        Theme::Nord => Some("window, .background { background-color:#2E3440; color:#D8DEE9; } headerbar { background-color:#3B4252; color:#D8DEE9; } textview, text { background-color:#2E3440; color:#D8DEE9; } entry { background-color:#2E3440; color:#D8DEE9; border-color:#4C566A; }"),
        Theme::CatppuccinFrappe => Some("window, .background { background-color:#303446; color:#C6D0F5; } headerbar { background-color:#292C3C; color:#C6D0F5; } textview, text { background-color:#303446; color:#C6D0F5; } entry { background-color:#292C3C; color:#C6D0F5; border-color:#51576D; }"),
        Theme::Everblush => Some("window, .background { background-color:#141B1E; color:#DADADA; } headerbar { background-color:#232A2D; color:#DADADA; } textview, text { background-color:#141B1E; color:#DADADA; } entry { background-color:#1B2225; color:#DADADA; border-color:#3D4548; }"),
        Theme::Horizon => Some("window, .background { background-color:#1C1E26; color:#D5D8DA; } headerbar { background-color:#232530; color:#D5D8DA; } textview, text { background-color:#1C1E26; color:#D5D8DA; } entry { background-color:#16161C; color:#D5D8DA; border-color:#3B3E52; }"),
        Theme::IrBlack => Some("window, .background { background-color:#000000; color:#F1F1F1; } headerbar { background-color:#0A0A0A; color:#F1F1F1; } textview, text { background-color:#000000; color:#F1F1F1; } entry { background-color:#000000; color:#F1F1F1; border-color:#333333; }"),
        Theme::Xterm => Some("window, .background { background-color:#000000; color:#E5E5E5; } headerbar { background-color:#111111; color:#E5E5E5; } textview, text { background-color:#000000; color:#E5E5E5; } entry { background-color:#111111; color:#E5E5E5; border-color:#555555; }"),
        // A custom scheme carries its own colours; see `custom_theme_css`.
        Theme::Custom => None,
    }
}

thread_local! {
    static THEME_PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Scale the whole interface by a percentage.
///
/// GTK has no single "zoom" property, so the scale is applied through the
/// settings backend that the GTK inspector's zoom control also drives. 100
/// restores the default and removes the override rather than setting 1.0, so
/// the desktop's own scaling is not pinned.
/// Path of the saved font choice.
fn font_path(home: &Path) -> PathBuf {
    home.join(".config/altair/gtk-font")
}

/// Read the saved font family and point size, defaulting to System at 12pt.
fn load_font_settings(home: &Path) -> (String, u32) {
    let text = std::fs::read_to_string(font_path(home)).unwrap_or_default();
    let mut parts = text.trim().split('|');
    let family = parts
        .next()
        .filter(|value| !value.is_empty())
        .unwrap_or("System")
        .to_string();
    let size = parts
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(12)
        .clamp(10, 28);
    (family, size)
}

/// Apply the chosen font family and point size to the whole interface.
fn apply_font_settings(home: &Path, family: &str, size: u32) {
    let size = size.clamp(10, 28);
    let family_css = if family == "System" {
        "inherit".to_string()
    } else {
        family.to_string()
    };
    let css = format!("* {{ font-family: {family_css}; font-size: {size}pt; }}");
    if let Some(display) = gtk::gdk::Display::default() {
        let css_provider = gtk::CssProvider::new();
        css_provider.load_from_data(&css);
        gtk::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    let path = font_path(home);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, format!("{family}|{size}"));
}

fn apply_zoom(percent: u32) {
    let percent = percent.clamp(80, 120);
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    if percent == 100 {
        // GTK's default text DPI; setting it explicitly is equivalent to
        // having no override.
        settings.set_property("gtk-xft-dpi", 96 * 1024);
        return;
    }
    // Text DPI is 1024 * points-per-inch; the default is 96 dpi.
    let dpi = (96.0 * (percent as f64 / 100.0) * 1024.0).round() as i32;
    settings.set_property("gtk-xft-dpi", dpi);
}

/// Make the chat scrollbar visible in every theme.
///
/// Adwaita draws a thin, low-contrast slider that disappears against the
/// lighter themes. A minimum width and an explicit colour keep it findable,
/// which matters because it is also the click target for jumping to the end.
fn apply_scrollbar_style() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        // `currentColor` is the theme's text colour, so these alphas adapt to
        // every theme: a dark theme gets a light bar and vice versa. The values
        // are deliberately low so the bar reads as a hint rather than a stripe.
        "scrollbar slider { min-width: 10px; min-height: 32px; border-radius: 6px; \
         background-color: alpha(currentColor, 0.22); } \
         scrollbar slider:hover { background-color: alpha(currentColor, 0.38); } \
         scrollbar slider:active { background-color: alpha(currentColor, 0.50); } \
         scrollbar trough { min-width: 12px; background-color: alpha(currentColor, 0.05); }",
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
}

/// Directory holding this app's custom colour schemes.
fn custom_styles_dir(home: &Path) -> PathBuf {
    harness_gtk::scheme::styles_dir(home, "altair")
}

/// Build the window CSS for a custom scheme.
///
/// Only the colours the scheme actually defines are emitted, so a partial
/// scheme inherits Adwaita's defaults for everything else instead of being
/// forced to specify the whole interface.
fn custom_theme_css(home: &Path, id: &str) -> Option<String> {
    let dir = custom_styles_dir(home);
    let colors = harness_gtk::scheme::scheme_colors(&dir, id)?;
    let bg = colors.text_bg.clone()?;
    let fg = colors.text_fg.clone()?;
    let selection = colors.selection_bg.clone().unwrap_or_else(|| fg.clone());
    let mut css = format!(
        "window, .background, headerbar {{ background-color:{bg}; color:{fg}; }} \
         textview, text {{ background-color:{bg}; color:{fg}; }} \
         entry {{ background-color:{bg}; color:{fg}; border-color:{selection}; }} \
         selection {{ background-color:{selection}; }}"
    );
    if let Some(dim) = colors.role_fg.clone() {
        css.push_str(&format!(" label.dim-label {{ color:{dim}; }}"));
    }
    Some(css)
}

/// Map a custom scheme onto the chat palette, falling back to `base` for any
/// colour the scheme leaves out.
fn custom_chat_palette(home: &Path, id: &str, base: SharedPalette) -> SharedPalette {
    let dir = custom_styles_dir(home);
    let Some(colors) = harness_gtk::scheme::scheme_colors(&dir, id) else {
        return base;
    };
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

fn apply_theme(theme: Theme, home: &Path, custom_id: Option<&str>) {
    apply_chat_palette(theme, home, custom_id);
    let manager = adw::StyleManager::default();
    manager.set_color_scheme(match theme {
        Theme::System => adw::ColorScheme::Default,
        Theme::Light | Theme::GoldenSand => adw::ColorScheme::ForceLight,
        Theme::Custom => {
            let dark = custom_id
                .map(|id| harness_gtk::scheme::is_dark(&custom_styles_dir(home), id))
                .unwrap_or(false);
            if dark {
                adw::ColorScheme::ForceDark
            } else {
                adw::ColorScheme::ForceLight
            }
        }
        _ => adw::ColorScheme::ForceDark,
    });
    if let Some(display) = gtk::gdk::Display::default() {
        THEME_PROVIDER.with(|slot| {
            if let Some(old) = slot.borrow_mut().take() {
                gtk::style_context_remove_provider_for_display(&display, &old);
            }
            let css = match theme {
                Theme::Custom => custom_id.and_then(|id| custom_theme_css(home, id)),
                _ => theme_css(theme).map(str::to_string),
            };
            if let Some(css) = css {
                let provider = gtk::CssProvider::new();
                provider.load_from_data(&css);
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
                *slot.borrow_mut() = Some(provider);
            }
        });
    }
}

thread_local! {
    static ALT_CHAT_VIEWS: RefCell<Vec<ChatView>> = const { RefCell::new(Vec::new()) };
}

fn chat_palette(theme: Theme) -> SharedPalette {
    let (user, agent, inline, fg, code_bg, code_fg, heading, link, role) = match theme {
        // The third value is the inline-code background. It is a subtle tint of
        // the chat background rather than a saturated colour, so a code span
        // reads as a highlight without competing with the text.
        Theme::GoldenSand => (
            "#F6EFDC", "#FFFFFF", "#FEF7EB", "#1F1F1F", "#FFFFFF", "#268BD2", "#1F1F1F", "#268BD2",
            "#657B83",
        ),
        Theme::Dracula => (
            "#44475A", "#282A36", "#323443", "#F8F8F2", "#1E1F29", "#8BE9FD", "#BD93F9", "#8BE9FD",
            "#6272A4",
        ),
        Theme::Nord => (
            "#434C5E", "#2E3440", "#333946", "#D8DEE9", "#2E3440", "#8FBCBB", "#88C0D0", "#88C0D0",
            "#7B88A1",
        ),
        Theme::CatppuccinFrappe => (
            "#414559", "#303446", "#2E3142", "#C6D0F5", "#292C3C", "#8CAAEE", "#CA9EE6", "#8CAAEE",
            "#838BA7",
        ),
        Theme::Everblush => (
            "#2A3134", "#141B1E", "#161D20", "#DADADA", "#1B2225", "#67B0E8", "#8CCF7E", "#67B0E8",
            "#7A8487",
        ),
        Theme::Horizon => (
            "#2E303E", "#1C1E26", "#1A1B22", "#D5D8DA", "#16161C", "#26BBD9", "#E95678", "#26BBD9",
            "#6C6F93",
        ),
        Theme::IrBlack => (
            "#1A1A1A", "#000000", "#0A0A0A", "#F1F1F1", "#000000", "#A8FF60", "#96CBFE", "#96CBFE",
            "#8A8A8A",
        ),
        Theme::Xterm => (
            "#1A1A1A", "#000000", "#121200", "#FFFF00", "#050505", "#00FFFF", "#FFFF00", "#5C5CFF",
            "#B0B0B0",
        ),
        Theme::Dark => (
            "#2B3036", "#1E1E1E", "#282A2D", "#F0F0F0", "#141414", "#9CDCFE", "#F5F5F5", "#6EA8FE",
            "#AAAAAA",
        ),
        // A custom scheme overrides these in `custom_chat_palette`; the
        // fallback keeps the view readable if the scheme omits a colour.
        Theme::System | Theme::Light | Theme::Custom => (
            "#EEF2F7", "#FFFFFF", "#FFFAF1", "#1F1F1F", "#FFFFFF", "#005CC5", "#1F1F1F", "#0969DA",
            "#6B6B6B",
        ),
    };
    // Bold follows the heading colour everywhere except Golden Sand, which
    // sets its own: the body text there is a mid-grey (#586E75), so weight
    // alone left bold reading as light as the surrounding prose.
    let bold = if matches!(theme, Theme::GoldenSand) {
        "#3A4A50"
    } else {
        heading
    };
    SharedPalette {
        user_bg: user.into(),
        agent_bg: agent.into(),
        inline_bg: inline.into(),
        inline_fg: fg.into(),
        code_bg: code_bg.into(),
        code_fg: code_fg.into(),
        heading_fg: heading.into(),
        bold_fg: bold.into(),
        link_fg: link.into(),
        role_fg: role.into(),
    }
}

fn register_chat_view(view: &ChatView) {
    ALT_CHAT_VIEWS.with(|views| {
        let mut views = views.borrow_mut();
        if !views
            .iter()
            .any(|existing| existing.text.buffer() == view.text.buffer())
        {
            views.push(view.clone());
        }
    });
}

fn apply_chat_palette(theme: Theme, home: &Path, custom_id: Option<&str>) {
    let base = chat_palette(theme);
    let palette = match (theme, custom_id) {
        (Theme::Custom, Some(id)) => custom_chat_palette(home, id, base),
        _ => base,
    };
    ALT_CHAT_VIEWS.with(|views| {
        for view in views.borrow().iter() {
            view.apply_palette(palette.clone());
        }
    });
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct GtkSettings {
    #[serde(default)]
    theme: Option<String>,
    profile: Option<String>,
    workspace: Option<String>,
    reasoning: Option<String>,
    policy: Option<String>,
    #[serde(default)]
    work_detail: Option<String>,
    #[serde(default)]
    collapse_work: Option<String>,
    #[serde(default)]
    disabled_skills: Vec<String>,
    #[serde(default)]
    disabled_plugins: Vec<String>,
    /// Interface scale as a percentage; 100 is the default.
    #[serde(default)]
    zoom: Option<u32>,
    /// Vertical split between the transcript and the composer, in pixels.
    #[serde(default)]
    composer_height: Option<i32>,
}

fn settings_path(home: &Path) -> PathBuf {
    home.join(".config/altair/gtk-settings.json")
}

fn load_settings(home: &Path) -> GtkSettings {
    std::fs::read_to_string(settings_path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn last_session_path(data_dir: &Path) -> PathBuf {
    data_dir.join("last-session")
}

fn load_last_session(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(last_session_path(data_dir))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn save_last_session(data_dir: &Path, id: &str) {
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(last_session_path(data_dir), format!("{id}\n"));
}

fn clear_last_session(data_dir: &Path) {
    let _ = std::fs::remove_file(last_session_path(data_dir));
}

fn save_settings(state: &Rc<RefCell<AppState>>) {
    let settings = {
        let st = state.borrow();
        GtkSettings {
            theme: Some(match (st.theme, st.custom_theme.as_deref()) {
                (Theme::Custom, Some(id)) => format!("{CUSTOM_PREFIX}{id}"),
                _ => theme_key(st.theme).to_string(),
            }),
            profile: st.profiles.get(st.current).map(|entry| entry.name.clone()),
            // Persist the workspace the agent actually runs in, never the
            // "all" filter, so the working directory survives a restart.
            workspace: active_workspace(&st).map(|item| item.id),
            reasoning: st.reasoning_override.clone(),
            policy: if st.workspace_write || st.policy_override == Some(ToolPolicy::Full) {
                Some("write".to_string())
            } else {
                st.policy_override.map(|policy| policy.label().to_string())
            },
            work_detail: Some(
                match st.work_detail {
                    WorkDetail::Compact => "compact",
                    WorkDetail::Standard => "standard",
                    WorkDetail::Detailed => "detailed",
                    WorkDetail::Verbose => "verbose",
                }
                .to_string(),
            ),
            collapse_work: Some(st.collapse_work.clone()),
            disabled_skills: st.disabled_skills.iter().cloned().collect(),
            disabled_plugins: st.disabled_plugins.iter().cloned().collect(),
            zoom: Some(st.zoom),
            composer_height: Some(st.composer_height),
        }
    };
    let path = settings_path(&state.borrow().home);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&settings) {
        let _ = std::fs::write(path, text);
    }
}

/// The concrete workspace behind the current selection. The picker may sit on
/// "All workspaces", in which case the workspace that matters is the one that
/// owns `workspace` (the directory the agent runs in).
fn active_workspace(st: &AppState) -> Option<Workspace> {
    st.workspaces
        .iter()
        .find(|item| item.id == st.workspace_id)
        .or_else(|| {
            st.workspaces
                .iter()
                .find(|item| Path::new(&item.path) == st.workspace.as_path())
        })
        .cloned()
}

struct AppState {
    runtime: Arc<Runtime>,
    home: PathBuf,
    base: PathBuf,
    data_dir: PathBuf,
    profiles: Vec<ProfileEntry>,
    current: usize,
    profile_combo: Option<gtk::ComboBoxText>,
    profile_refreshing: bool,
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
    /// Id of the active custom scheme, when `theme` is `Theme::Custom`.
    custom_theme: Option<String>,
    tool_rows: Vec<ToolCard>,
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
    last_usage: Option<(u64, u64, u64)>,
    reasoning_override: Option<String>,
    policy_override: Option<ToolPolicy>,
    workspace_write: bool,
    work_detail: WorkDetail,
    collapse_work: String,
    theme: Theme,
    /// Interface scale as a percentage; 100 is the default.
    zoom: u32,
    composer_height: i32,
}

fn profile_provider(profile: &Profile) -> providers::Spec {
    profile
        .provider
        .as_deref()
        .and_then(providers::spec)
        .or_else(|| {
            providers::PROVIDERS.iter().copied().find(|spec| {
                spec.id != "local" && profile.endpoint.as_deref() == Some(spec.endpoint)
            })
        })
        .unwrap_or(providers::PROVIDERS[1])
}

/// Keys resolve in the engine, like every other app.
fn profile_key(profile: &Profile) -> Option<String> {
    let spec = profile_provider(profile);
    providers::api_key_with(&spec, profile.api_key_env.as_deref())
        .ok()
        .flatten()
}

fn build_config(
    workspace: &Path,
    data_dir: &Path,
    profile: &Profile,
    cancel: Arc<AtomicBool>,
    approver: Arc<dyn Approver>,
    mcp: Arc<Vec<Arc<harness_engine::mcp::McpServer>>>,
    plugins: Arc<Vec<Plugin>>,
    disabled_skills: &[String],
    disabled_plugins: &[String],
    policy_override: Option<ToolPolicy>,
    workspace_write: bool,
    reasoning_override: Option<&str>,
) -> anyhow::Result<Config> {
    let spec = profile_provider(profile);
    let endpoint = profile
        .endpoint
        .clone()
        .unwrap_or_else(|| spec.endpoint.to_string());
    if endpoint.is_empty() {
        anyhow::bail!("profile has no endpoint");
    }
    let api_key = profile_key(profile);
    if spec.key_env.is_some() && api_key.is_none() {
        anyhow::bail!(
            "missing {} — add it to ~/.config/sirius-harness/secrets.env (mode 600)",
            profile
                .api_key_env
                .as_deref()
                .or(spec.key_env)
                .unwrap_or("API key")
        );
    }
    // Caps, sampling and the context window come from the provider table in the
    // engine, so this app and the Deneb/Lyra backend cannot disagree.
    let defaults = spec.defaults_with(Some(profile));
    let max_tokens = defaults.max_tokens;
    let context_limit = defaults.context_limit;
    let policy = policy_override
        .or_else(|| profile.tool_policy.as_deref().and_then(ToolPolicy::parse))
        .unwrap_or(ToolPolicy::ReadOnly);
    Ok(Config {
        endpoint,
        model: profile.model.clone(),
        api_key,
        remote: true,
        workspace: workspace.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        max_steps: std::env::var("HARNESS_MAX_STEPS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|value| *value > 0)
            .unwrap_or(128),
        max_tokens,
        temperature: defaults.temperature,
        policy,
        plugins,
        mcp,
        scopes: ToolScopes {
            allow: Vec::new(),
            deny: if workspace_write {
                vec!["host_bash".into(), "mcp__*".into(), "plugin__*".into()]
            } else {
                Vec::new()
            },
            rules: Vec::new(),
        },
        approver,
        dry_run: false,
        think: profile.think.unwrap_or(false),
        reasoning_effort: reasoning_override
            .map(str::to_string)
            .or_else(|| profile.reasoning_effort.clone()),
        disabled_skills: disabled_skills.to_vec(),
        disabled_plugins: disabled_plugins.to_vec(),
        governor: Governor::new(
            ModelInfo {
                model: profile.model.clone(),
                n_ctx: context_limit,
                slots: 1,
            },
            context_limit,
            max_tokens,
        ),
        cancel: Some(cancel),
        depth: 0,
        max_depth: profile.max_depth.unwrap_or(0),
        max_children: profile.max_children.unwrap_or(0),
        mode: std::env::var("HARNESS_MODE")
            .ok()
            .and_then(|value| harness_engine::agent::AgentMode::parse(&value))
            .unwrap_or(harness_engine::agent::AgentMode::Chat),
        web: false,
        allow_downloads: false,
        hide_tool_result_get: true,
        automation_mode: false,
    })
}

fn load_profiles(home: &Path) -> Vec<ProfileEntry> {
    let path = home.join(".config/altair/models.json");
    let bundled =
        serde_json::from_str::<registry::Registry>(include_str!("../../altair/config/models.json"))
            .ok();
    let registry = registry::load(&path)
        .ok()
        .flatten()
        .or_else(|| bundled.clone());
    let Some(mut registry) = registry else {
        return Vec::new();
    };
    if let Some(bundled) = bundled {
        for (name, profile) in bundled.models {
            registry.models.entry(name).or_insert(profile);
        }
    }
    let default = registry.default.clone();
    let mut entries: Vec<_> = registry
        .models
        .into_iter()
        .map(|(name, profile)| ProfileEntry { name, profile })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries.sort_by_key(|entry| {
        provider_manager::order_rank(
            &path,
            entry.profile.provider.as_deref().unwrap_or(""),
            &entry.profile.model,
        )
    });
    if let Some(default) = default {
        if let Some(index) = entries.iter().position(|entry| entry.name == default) {
            entries.rotate_left(index);
        }
    }
    entries
}

fn prompt_text<F: FnOnce(String) + 'static>(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    initial: &str,
    callback: F,
) {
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

fn update_session_meta(
    runtime: &Runtime,
    data: &Path,
    id: &str,
    title: Option<String>,
    pinned: Option<bool>,
) {
    let mut index = runtime
        .block_on(SessionIndex::load(data))
        .unwrap_or_default();
    let meta = index
        .sessions
        .entry(id.to_string())
        .or_insert_with(SessionMeta::default);
    if let Some(title) = title {
        meta.title = Some(title);
    }
    if let Some(pinned) = pinned {
        meta.pinned = pinned;
    }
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
    if session.is_empty() || content.trim().is_empty() {
        return;
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.set_margin_start(16);
    row.set_margin_end(16);
    row.set_margin_top(2);
    row.set_margin_bottom(8);
    let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
    copy.add_css_class("flat");
    copy.set_tooltip_text(Some("Copy response"));
    let text_copy = content.to_string();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&text_copy);
        }
    });
    row.append(&copy);
    let message_id = format!("{session}:{message_index}");
    let up = gtk::Button::with_label("👍");
    up.add_css_class("flat");
    up.set_tooltip_text(Some("Good response"));
    let state_up = state.clone();
    let status_up = status.clone();
    let session_up = session.to_string();
    let id_up = message_id.clone();
    up.connect_clicked(move |button| {
        let data = state_up.borrow().data_dir.clone();
        let _ = feedback::append(
            &data,
            &FeedbackEntry::new(session_up.clone(), id_up.clone(), 1, None),
        );
        button.add_css_class("accent");
        status_up.set_text("Feedback saved");
    });
    row.append(&up);
    let down = gtk::Button::with_label("👎");
    down.add_css_class("flat");
    down.set_tooltip_text(Some("Bad response"));
    let state_down = state.clone();
    let status_down = status.clone();
    let session_down = session.to_string();
    let id_down = message_id.clone();
    let window_down = window.clone();
    down.connect_clicked(move |button| {
        let state_reason = state_down.clone();
        let data = state_reason.borrow().data_dir.clone();
        let session_reason = session_down.clone();
        let id_reason = id_down.clone();
        let status_reason = status_down.clone();
        prompt_text(&window_down, "What was wrong?", "", move |reason| {
            let reason = reason.trim().to_string();
            let _ = feedback::append(
                &data,
                &FeedbackEntry::new(
                    session_reason.clone(),
                    id_reason.clone(),
                    -1,
                    (!reason.is_empty()).then_some(reason),
                ),
            );
            status_reason.set_text("Feedback saved");
        });
        button.add_css_class("accent");
    });
    row.append(&down);
    let branch = gtk::Button::with_label("Branch");
    branch.add_css_class("flat");
    branch.set_tooltip_text(Some("Branch from this response"));
    let state_branch = state.clone();
    let list_branch = list.clone();
    let status_branch = status.clone();
    let session_branch = session.to_string();
    branch.connect_clicked(move |_| {
        let (runtime, data) = {
            let st = state_branch.borrow();
            (st.runtime.clone(), st.data_dir.clone())
        };
        let result = runtime.block_on(async {
            let source = Session::open(&data, &session_branch).await?;
            source
                .fork_at(&data, message_index.saturating_add(1), None)
                .await
        });
        match result {
            Ok(fork) => {
                refresh_sessions(&state_branch, &list_branch);
                for index in 0.. {
                    let Some(row) = list_branch.row_at_index(index) else {
                        break;
                    };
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
        for tag in [
            "assistant-body",
            "md-code",
            "md-inline-code",
            "md-quote",
            "md-list",
        ] {
            buffer.remove_tag_by_name(tag, &line_start, &line_end);
        }
    }
    let mut end = buffer.end_iter();
    let anchor = buffer.create_child_anchor(&mut end);
    view.add_child_at_anchor(&row, &anchor);
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn format_session(
    runtime: &Runtime,
    data: &Path,
    id: &str,
    format: &str,
) -> Option<(String, String)> {
    let session = runtime.block_on(Session::open(data, id)).ok()?;
    let messages = runtime.block_on(session.load_messages()).ok()?;
    let title = runtime
        .block_on(session::list_sessions(data))
        .ok()
        .and_then(|(items, _)| {
            items
                .into_iter()
                .find(|item| item.id == id)
                .map(|item| item.title)
        })
        .unwrap_or_else(|| "Altair chat".to_string());
    let mut text = String::new();
    for message in &messages {
        if message.role == "system" {
            continue;
        }
        let role = if message.role == "assistant" {
            "Altair"
        } else if message.role == "user" {
            "You"
        } else {
            "Tool"
        };
        let content = message.content.clone().unwrap_or_default();
        match format {
            "md" => text.push_str(&format!("## {role}\n\n{content}\n\n")),
            "html" => text.push_str(&format!(
                "<h3>{role}</h3><pre>{}</pre>",
                html_escape(&content)
            )),
            "json" => {}
            _ => text.push_str(&format!("{role}:\n{content}\n\n")),
        }
    }
    if format == "json" {
        text = serde_json::to_string_pretty(
            &serde_json::json!({"title": title, "session": id, "messages": messages}),
        )
        .unwrap_or_default();
    }
    if format == "html" {
        text = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>{}</title><body>{}</body>",
            html_escape(&title),
            text
        );
    }
    Some((title, text))
}

fn export_session(
    parent: &impl IsA<gtk::Window>,
    runtime: &Runtime,
    data: &Path,
    id: &str,
    format: &str,
) {
    let Some((title, text)) = format_session(runtime, data, id, format) else {
        return;
    };
    let chooser = gtk::FileChooserNative::builder()
        .title("Export chat")
        .transient_for(parent)
        .action(gtk::FileChooserAction::Save)
        .build();
    chooser.set_current_name(&format!("{}.{}", title.replace(['/', '\\'], "-"), format));
    chooser.connect_response(move |chooser, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(path) = chooser.file().and_then(|file| file.path()) {
                let _ = std::fs::write(path, &text);
            }
        }
        chooser.destroy();
    });
    chooser.show();
}

/// Whether a chat belongs in the sidebar for the selected workspace filter and
/// search query. It is one predicate so the "nothing is silently hidden" rule
/// can be asserted directly:
/// - "All workspaces" shows everything,
/// - a pinned chat survives any workspace filter (it is a deliberate keep),
/// - an untagged chat predates workspace tagging and must never vanish,
/// - and only search narrows the result further.
fn chat_visible(item: &SessionSummary, workspace_id: &str, query: &str) -> bool {
    let matches_workspace = workspace_id == ALL_WORKSPACES
        || item.pinned
        || item.workspace == workspace_id
        // Legacy untagged chats belong to Home, not to every workspace.
        || (workspace_id == "home" && item.workspace.is_empty());
    matches_workspace && (query.is_empty() || item.title.to_lowercase().contains(query))
}

fn refresh_sessions(state: &Rc<RefCell<AppState>>, list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let st = state.borrow();
    let query = st.search.to_lowercase();
    for item in st
        .sessions
        .iter()
        .filter(|item| chat_visible(item, &st.workspace_id, &query))
    {
        let label = gtk::Label::new(Some(&item.title));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_hexpand(true);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let check = gtk::CheckButton::new();
        check.set_active(st.selected.contains(&item.id));
        let state_select = state.clone();
        let id_select = item.id.clone();
        check.connect_toggled(move |check| {
            let mut st = state_select.borrow_mut();
            if check.is_active() {
                st.selected.insert(id_select.clone());
            } else {
                st.selected.remove(&id_select);
            }
        });
        content.append(&check);
        content.append(&label);
        if item.pinned {
            let pin = gtk::Label::new(Some("PIN"));
            pin.add_css_class("caption");
            pin.add_css_class("accent");
            content.append(&pin);
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_widget_name(&item.id);
        list.append(&row);
    }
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

fn fill_palette(list: &gtk::ListBox, commands: &Rc<Vec<(String, Box<dyn Fn()>)>>, query: &str) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let query = query.to_lowercase();
    for (index, (name, _)) in commands.iter().enumerate() {
        if !query.is_empty() && !name.to_lowercase().contains(&query) {
            continue;
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&gtk::Label::new(Some(name))));
        row.set_widget_name(&index.to_string());
        list.append(&row);
    }
}

fn show_command_palette(parent: &impl IsA<gtk::Window>, commands: Vec<(String, Box<dyn Fn()>)>) {
    let window = gtk::Window::builder()
        .title("Commands")
        .transient_for(parent)
        .modal(true)
        .default_width(520)
        .default_height(420)
        .build();
    let header = adw::HeaderBar::new();
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Type a command…"));
    header.set_title_widget(Some(&search));
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .build();
    let commands = Rc::new(commands);
    fill_palette(&list, &commands, "");
    let commands_search = commands.clone();
    let list_search = list.clone();
    search.connect_search_changed(move |entry| {
        fill_palette(&list_search, &commands_search, &entry.text())
    });
    let commands_activate = commands.clone();
    let window_activate = window.clone();
    list.connect_row_activated(move |_, row| {
        if let Ok(index) = row.widget_name().parse::<usize>() {
            if let Some((_, action)) = commands_activate.get(index) {
                action();
            }
        }
        window_activate.close();
    });
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    window.set_child(Some(&toolbar));
    let key = gtk::EventControllerKey::new();
    let window_key = window.clone();
    key.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            window_key.close();
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    window.add_controller(key);
    window.present();
    search.grab_focus();
}

fn show_file_panel(
    parent: &impl IsA<gtk::Window>,
    root: &std::path::Path,
    title: &str,
    images: bool,
) {
    let window = gtk::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(true)
        .default_width(620)
        .default_height(560)
        .build();
    let header = adw::HeaderBar::new();
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .build();
    let rename_file = gtk::Button::with_label("Rename");
    let delete_file = gtk::Button::with_label("Delete");
    rename_file.set_sensitive(false);
    delete_file.set_sensitive(false);
    header.pack_end(&delete_file);
    header.pack_end(&rename_file);
    let selected_file: Rc<RefCell<Option<(PathBuf, gtk::ListBoxRow)>>> =
        Rc::new(RefCell::new(None));
    let rename_state = selected_file.clone();
    let delete_state = selected_file.clone();
    let button_rename = rename_file.clone();
    let button_delete = delete_file.clone();
    list.connect_row_selected(move |_, row| {
        let current = row.map(|row| (row.widget_name().to_string(), row.clone()));
        let has = current.is_some();
        *rename_state.borrow_mut() = current
            .as_ref()
            .map(|(path, row)| (PathBuf::from(path), row.clone()));
        *delete_state.borrow_mut() = current.map(|(path, row)| (PathBuf::from(path), row));
        button_rename.set_sensitive(has);
        button_delete.set_sensitive(has);
    });
    let window_rename = window.clone();
    let list_rename = list.clone();
    let selected_rename = selected_file.clone();
    rename_file.connect_clicked(move |_| {
        let Some((path, row)) = selected_rename.borrow().clone() else {
            return;
        };
        let initial = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let list_prompt = list_rename.clone();
        let path_prompt = path.clone();
        prompt_text(&window_rename, "Rename file", &initial, move |name| {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            let Some(parent) = path_prompt.parent() else {
                return;
            };
            let target = parent.join(name);
            if target.exists() {
                return;
            }
            if std::fs::rename(&path_prompt, &target).is_ok() {
                if let Some(child) = row.child() {
                    if let Some(label) = child.downcast_ref::<gtk::Label>() {
                        label.set_text(&target.to_string_lossy());
                    }
                }
                row.set_widget_name(&target.to_string_lossy());
                list_prompt.select_row(None::<&gtk::ListBoxRow>);
            }
        });
    });
    let window_delete = window.clone();
    let list_delete = list.clone();
    let selected_delete = selected_file.clone();
    delete_file.connect_clicked(move |_| {
        let Some((path, row)) = selected_delete.borrow().clone() else {
            return;
        };
        let dialog = adw::MessageDialog::new(
            Some(&window_delete),
            Some("Delete file?"),
            Some(&format!("Delete {}?", path.display())),
        );
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("delete", "Delete");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let list_after = list_delete.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "delete" {
                return;
            }
            if std::fs::remove_file(&path).is_ok() {
                list_after.remove(&row);
            }
        });
        dialog.present();
    });
    let mut count = 0;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 3 || count > 300 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if !path
                    .file_name()
                    .map(|name| name.to_string_lossy().starts_with('.'))
                    .unwrap_or(false)
                {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let ext = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let wanted = if images {
                matches!(
                    ext.as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg"
                )
            } else {
                true
            };
            if !wanted {
                continue;
            }
            let row = gtk::ListBoxRow::new();
            let label = gtk::Label::new(Some(
                &path.strip_prefix(root).unwrap_or(&path).to_string_lossy(),
            ));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            row.set_child(Some(&label));
            row.set_widget_name(&path.to_string_lossy());
            let path_open = path.clone();
            row.connect_activate(move |_| {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&path_open)
                    .spawn();
            });
            list.append(&row);
            count += 1;
        }
    }
    if count == 0 {
        list.append(&gtk::ListBoxRow::new());
    }
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    window.set_child(Some(&toolbar));
    window.present();
}

fn show_tasks_panel(parent: &impl IsA<gtk::Window>, runtime: &Runtime, data: &std::path::Path) {
    let window = gtk::Window::builder()
        .title("Tasks")
        .transient_for(parent)
        .modal(true)
        .default_width(620)
        .default_height(520)
        .build();
    let header = adw::HeaderBar::new();
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .build();
    let tasks = runtime
        .block_on(harness_engine::automations::load(
            &data.join("automations.json"),
        ))
        .unwrap_or_default();
    if tasks.is_empty() {
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&gtk::Label::new(Some("No automation tasks"))));
        list.append(&row);
    } else {
        for task in tasks {
            let row = gtk::ListBoxRow::new();
            let box_ = gtk::Box::new(gtk::Orientation::Vertical, 2);
            box_.append(&gtk::Label::new(Some(&task.title)));
            let detail = gtk::Label::new(Some(&format!("{} at {}", task.frequency, task.time)));
            detail.add_css_class("dim-label");
            box_.append(&detail);
            row.set_child(Some(&box_));
            list.append(&row);
        }
    }
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    window.set_child(Some(&toolbar));
    window.present();
}

fn block_combo_scroll(combo: &gtk::ComboBoxText) {
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::HORIZONTAL,
    );
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    scroll.connect_scroll(|_, _, _| gtk::glib::Propagation::Stop);
    combo.add_controller(scroll);
}

fn refresh_profile_picker(state: &Rc<RefCell<AppState>>) {
    let (combo, names, current) = {
        let st = state.borrow();
        (
            st.profile_combo.clone(),
            st.profiles
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>(),
            st.current,
        )
    };
    if let Some(combo) = combo {
        state.borrow_mut().profile_refreshing = true;
        combo.remove_all();
        for name in names {
            combo.append_text(&name);
        }
        combo.set_active(Some(current as u32));
        state.borrow_mut().profile_refreshing = false;
    }
}

fn parse_provider_models(text: &str) -> Vec<ManagedModel> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| {
            let mut parts = line.split('|').map(str::trim);
            let id = parts.next()?.to_string();
            if id.is_empty() {
                return None;
            }
            let name = parts.next().unwrap_or("").to_string();
            let context = parts.next().and_then(|value| value.parse::<usize>().ok());
            let max = parts.next().and_then(|value| value.parse::<u32>().ok());
            Some(ManagedModel {
                id,
                name,
                context_window: context,
                max_tokens: max,
            })
        })
        .collect()
}

fn open_provider_form(
    parent: &impl IsA<gtk::Window>,
    manager: &impl IsA<gtk::Window>,
    state: &Rc<RefCell<AppState>>,
    path: &std::path::Path,
    existing: Option<ManagedProvider>,
) {
    let window = adw::Window::builder()
        .title("Model provider")
        .transient_for(manager)
        .modal(true)
        .default_width(560)
        .default_height(500)
        .build();
    let header = adw::HeaderBar::new();
    let cancel = gtk::Button::with_label("Cancel");
    let delete = gtk::Button::with_label("Delete provider");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    delete.set_visible(existing.is_some());
    delete.add_css_class("destructive-action");
    header.pack_start(&cancel);
    header.pack_start(&delete);
    header.pack_end(&save);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    body.set_margin_start(12);
    body.set_margin_end(12);
    let id = gtk::Entry::new();
    id.set_text(existing.as_ref().map(|p| p.id.as_str()).unwrap_or(""));
    id.set_editable(existing.is_none());
    let display = gtk::Entry::new();
    display.set_text(
        existing
            .as_ref()
            .map(|p| p.display_name.as_str())
            .unwrap_or(""),
    );
    let base = gtk::Entry::new();
    base.set_text(
        existing
            .as_ref()
            .map(|p| p.base_url.as_str())
            .unwrap_or("https://"),
    );
    let key = gtk::Entry::new();
    key.set_visibility(false);
    key.set_placeholder_text(Some("leave blank to keep saved key"));
    let models = gtk::TextView::new();
    models.set_wrap_mode(gtk::WrapMode::WordChar);
    models.buffer().set_text(
        &existing
            .as_ref()
            .map(|p| {
                p.models
                    .iter()
                    .map(|m| {
                        format!(
                            "{} | {} | {} | {}",
                            m.id,
                            m.name,
                            m.context_window.unwrap_or(131072),
                            m.max_tokens.unwrap_or(8192)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(
                        "
",
                    )
            })
            .unwrap_or_default(),
    );
    let scroller = gtk::ScrolledWindow::builder()
        .child(&models)
        .min_content_height(120)
        .build();
    let model_order_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let move_up = gtk::Button::with_label("Move model up");
    let move_down = gtk::Button::with_label("Move model down");
    model_order_row.append(&move_up);
    model_order_row.append(&move_down);
    for (label, widget) in [
        ("Provider ID", id.clone().upcast::<gtk::Widget>()),
        ("Display name", display.clone().upcast()),
        ("Base URL", base.clone().upcast()),
        (
            "API protocol",
            gtk::Label::new(Some("OpenAI Chat Completions")).upcast(),
        ),
        ("API key", key.clone().upcast()),
        (
            "Models · id | name | context | max output",
            scroller.clone().upcast(),
        ),
    ] {
        let label = gtk::Label::new(Some(label));
        label.set_xalign(0.0);
        label.add_css_class("dim-label");
        body.append(&label);
        body.append(&widget);
    }
    let body_scroll = gtk::ScrolledWindow::builder()
        .child(&body)
        .vexpand(true)
        .build();
    let fetch = gtk::Button::with_label("Fetch available models");
    body.append(&fetch);
    let discovered_list = gtk::ListBox::new();
    let discovered_search = gtk::SearchEntry::new();
    discovered_search.set_placeholder_text(Some("Search discovered models, e.g. nemo free"));
    let list_filter = discovered_list.clone();
    discovered_search.connect_search_changed(move |entry| {
        let query = entry.text().to_lowercase();
        let terms: Vec<String> = query.split_whitespace().map(str::to_string).collect();
        let mut child = list_filter.first_child();
        while let Some(widget) = child {
            if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() {
                let haystack = row.widget_name().to_lowercase();
                row.set_visible(terms.iter().all(|term| haystack.contains(term)));
            }
            child = widget.next_sibling();
        }
    });
    let discovered_scroll = gtk::ScrolledWindow::builder()
        .child(&discovered_list)
        .min_content_height(100)
        .max_content_height(180)
        .build();
    let apply_discovered = gtk::Button::with_label("Apply selected models");
    apply_discovered.set_sensitive(false);
    let discovered_checks: Rc<RefCell<Vec<(ManagedModel, gtk::CheckButton)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let state_fetch = state.clone();
    let base_fetch = base.clone();
    let key_fetch = key.clone();
    let models_fetch = models.clone();
    let window_fetch = window.clone();
    let existing_id = existing.as_ref().map(|provider| provider.id.clone());
    let list_fetch = discovered_list.clone();
    let checks_fetch = discovered_checks.clone();
    let apply_fetch = apply_discovered.clone();
    let scroll_fetch = body_scroll.clone();
    fetch.connect_clicked(move |_| {
        let runtime = state_fetch.borrow().runtime.clone();
        let base_url = base_fetch.text().to_string();
        let key_value = key_fetch.text().to_string();
        let key_value = if key_value.trim().is_empty() {
            existing_id
                .as_deref()
                .and_then(provider_manager::keychain_get)
                .unwrap_or_default()
        } else {
            key_value
        };
        match runtime.block_on(provider_manager::discover(
            &base_url,
            Some(key_value.as_str()).filter(|value| !value.trim().is_empty()),
        )) {
            Ok(found) => {
                while let Some(child) = list_fetch.first_child() {
                    list_fetch.remove(&child);
                }
                let mut checks = checks_fetch.borrow_mut();
                checks.clear();
                let existing_text = models_fetch
                    .buffer()
                    .text(
                        &models_fetch.buffer().start_iter(),
                        &models_fetch.buffer().end_iter(),
                        true,
                    )
                    .to_string();
                let existing_ids: std::collections::HashSet<String> =
                    parse_provider_models(&existing_text)
                        .into_iter()
                        .map(|model| model.id)
                        .collect();
                for model in found {
                    let check = gtk::CheckButton::new();
                    check.set_active(existing_ids.contains(&model.id));
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    row.set_margin_top(4);
                    row.set_margin_bottom(4);
                    row.append(&check);
                    let id = gtk::Label::new(Some(&model.id));
                    id.set_xalign(0.0);
                    id.set_hexpand(true);
                    row.append(&id);
                    let item = gtk::ListBoxRow::new();
                    item.set_widget_name(&model.id);
                    item.set_child(Some(&row));
                    list_fetch.append(&item);
                    checks.push((
                        ManagedModel {
                            id: model.id,
                            name: model.name,
                            context_window: model.context_window,
                            max_tokens: model.max_tokens,
                        },
                        check,
                    ));
                }
                apply_fetch.set_sensitive(true);
                let adjustment = scroll_fetch.vadjustment();
                adjustment.set_value(adjustment.upper());
            }
            Err(error) => {
                let dialog = adw::MessageDialog::new(
                    Some(&window_fetch),
                    Some("Model discovery failed"),
                    Some(&format!("{error:#}")),
                );
                dialog.add_response("close", "Close");
                dialog.present();
            }
        }
    });
    let fetch_base = fetch.clone();
    let fetch_key = fetch.clone();
    base.connect_activate(move |_| fetch_base.emit_clicked());
    key.connect_activate(move |_| fetch_key.emit_clicked());
    let fetch_controller = fetch.clone();
    let base_controller = base.clone();
    let key_controller = key.clone();
    let key_events = gtk::EventControllerKey::new();
    key_events.set_propagation_phase(gtk::PropagationPhase::Capture);
    key_events.connect_key_pressed(move |_, key, _, _| {
        if (key == gtk::gdk::Key::Return || key == gtk::gdk::Key::KP_Enter)
            && (base_controller.has_focus() || key_controller.has_focus())
        {
            fetch_controller.emit_clicked();
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    window.add_controller(key_events);
    let checks_apply = discovered_checks.clone();
    let models_apply = models.clone();
    apply_discovered.connect_clicked(move |_| {
        let selected: Vec<ManagedModel> = checks_apply
            .borrow()
            .iter()
            .filter(|(_, check)| check.is_active())
            .map(|(model, _)| model.clone())
            .collect();
        let text = selected
            .iter()
            .map(|model| {
                format!(
                    "{} | {} | {} | {}",
                    model.id,
                    model.name,
                    model.context_window.unwrap_or(131072),
                    model.max_tokens.unwrap_or(8192)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        models_apply.buffer().set_text(&text);
    });
    let discovered_label = gtk::Label::new(Some("Discovered models"));
    discovered_label.set_xalign(0.0);
    discovered_label.add_css_class("dim-label");
    body.append(&discovered_label);
    body.append(&discovered_search);
    body.append(&discovered_scroll);
    body.append(&apply_discovered);
    let models_up = models.clone();
    move_up.connect_clicked(move |_| {
        let buffer = models_up.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string();
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        let line = iter.line() as usize;
        if line > 0 && line < lines.len() {
            lines.swap(line, line - 1);
            buffer.set_text(&lines.join("\n"));
            if let Some(next) = buffer.iter_at_line((line - 1) as i32) {
                buffer.place_cursor(&next);
            }
        }
    });
    let models_down = models.clone();
    move_down.connect_clicked(move |_| {
        let buffer = models_down.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string();
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        let line = iter.line() as usize;
        if line + 1 < lines.len() {
            lines.swap(line, line + 1);
            buffer.set_text(&lines.join("\n"));
            if let Some(next) = buffer.iter_at_line((line + 1) as i32) {
                buffer.place_cursor(&next);
            }
        }
    });
    body.append(&model_order_row);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&body_scroll));
    window.set_content(Some(&content));
    window.set_resizable(true);
    let state_save = state.clone();
    let path_save = path.to_path_buf();
    let parent_save = parent.clone();
    let manager_save = manager.clone();
    let window_save = window.clone();
    let checks_save = discovered_checks.clone();
    save.connect_clicked(move |_| {
        let id_value = id.text().to_string();
        let mut models_value = parse_provider_models(
            &models
                .buffer()
                .text(
                    &models.buffer().start_iter(),
                    &models.buffer().end_iter(),
                    true,
                )
                .to_string(),
        );
        for (model, check) in checks_save.borrow().iter() {
            let present = models_value.iter().any(|item| item.id == model.id);
            if check.is_active() && !present {
                models_value.push(model.clone());
            } else if !check.is_active() && present {
                models_value.retain(|item| item.id != model.id);
            }
        }
        let provider = ManagedProvider {
            id: id_value.trim().to_string(),
            display_name: if display.text().trim().is_empty() {
                id_value.trim().to_string()
            } else {
                display.text().to_string()
            },
            base_url: base.text().to_string(),
            api: "openai-completions".to_string(),
            api_key_env: String::new(),
            key_present: false,
            models: models_value,
        };
        if let Err(error) = provider_manager::save(
            &path_save,
            &provider,
            Some(key.text().as_str()).filter(|value| !value.trim().is_empty()),
        ) {
            let dialog = adw::MessageDialog::new(
                Some(&window_save),
                Some("Could not save provider"),
                Some(&format!("{error:#}")),
            );
            dialog.add_response("close", "Close");
            dialog.present();
            return;
        }
        let home_save = state_save.borrow().home.clone();
        let profiles_save = load_profiles(&home_save);
        {
            let mut st = state_save.borrow_mut();
            st.profiles = profiles_save;
            st.current = 0;
        }
        refresh_profile_picker(&state_save);
        window_save.close();
        let manager_defer = manager_save.clone();
        let parent_defer = parent_save.clone();
        let state_defer = state_save.clone();
        gtk::glib::idle_add_local_once(move || {
            manager_defer.close();
            show_provider_manager(&parent_defer, &state_defer);
        });
    });
    let window_cancel = window.clone();
    cancel.connect_clicked(move |_| window_cancel.close());
    if let Some(provider_id) = existing.as_ref().map(|provider| provider.id.clone()) {
        let parent_delete = parent.clone();
        let manager_delete = manager.clone();
        let state_delete = state.clone();
        let path_delete = path.to_path_buf();
        let window_delete = window.clone();
        delete.connect_clicked(move |_| {
            let dialog = adw::MessageDialog::new(
                Some(&window_delete),
                Some("Delete provider?"),
                Some(&format!(
                    "Delete provider “{provider_id}” and all of its models?"
                )),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("delete", "Delete");
            dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            let provider_id = provider_id.clone();
            let state_after = state_delete.clone();
            let parent_after = parent_delete.clone();
            let manager_after = manager_delete.clone();
            let path_after = path_delete.clone();
            let window_after = window_delete.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "delete" {
                    return;
                }
                let _ = provider_manager::remove(&path_after, &provider_id);
                let home = state_after.borrow().home.clone();
                let profiles = load_profiles(&home);
                {
                    let mut st = state_after.borrow_mut();
                    st.profiles = profiles;
                    st.current = 0;
                }
                refresh_profile_picker(&state_after);
                window_after.close();
                manager_after.close();
                let parent_defer = parent_after.clone();
                let state_defer = state_after.clone();
                gtk::glib::idle_add_local_once(move || {
                    show_provider_manager(&parent_defer, &state_defer)
                });
            });
            dialog.present();
        });
    }
    window.present();
}

fn move_managed_provider(
    parent: &impl IsA<gtk::Window>,
    manager: &impl IsA<gtk::Window>,
    state: &Rc<RefCell<AppState>>,
    path: &std::path::Path,
    id: &str,
    delta: i32,
) {
    let mut providers = provider_manager::list(path).unwrap_or_default();
    let Some(position) = providers.iter().position(|provider| provider.id == id) else {
        return;
    };
    let target = position as i32 + delta;
    if target < 0 || target as usize >= providers.len() {
        return;
    }
    providers.swap(position, target as usize);
    let order: Vec<(String, Vec<String>)> = providers
        .iter()
        .map(|provider| {
            (
                provider.id.clone(),
                provider
                    .models
                    .iter()
                    .map(|model| model.id.clone())
                    .collect(),
            )
        })
        .collect();
    let _ = provider_manager::set_order(path, &order);
    let parent_defer = parent.clone();
    let state_defer = state.clone();
    manager.close();
    gtk::glib::idle_add_local_once(move || show_provider_manager(&parent_defer, &state_defer));
}

fn show_provider_manager(parent: &impl IsA<gtk::Window>, state: &Rc<RefCell<AppState>>) {
    let window = adw::Window::builder()
        .title("Model providers")
        .transient_for(parent)
        .modal(true)
        .default_width(620)
        .default_height(560)
        .resizable(true)
        .build();
    let header = adw::HeaderBar::new();
    let add = gtk::Button::with_label("Add provider");
    let gateway = gtk::Button::with_label("Add OpenRouter");
    header.pack_end(&add);
    header.pack_end(&gateway);
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .build();
    let path = state.borrow().home.join(".config/altair/models.json");
    let providers = provider_manager::list(&path).unwrap_or_default();
    if providers.is_empty() {
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&gtk::Label::new(Some("No custom providers yet"))));
        list.append(&row);
    }
    for provider in providers {
        let row = gtk::ListBoxRow::new();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        content.set_margin_start(8);
        content.set_margin_end(8);
        let label = gtk::Label::new(Some(&format!(
            "{} · {} · {} model(s) · key {}",
            provider.display_name,
            provider.id,
            provider.models.len(),
            if provider.key_present {
                "saved"
            } else {
                "missing"
            }
        )));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        let up = gtk::Button::with_label("↑");
        let down = gtk::Button::with_label("↓");
        let edit = gtk::Button::with_label("Edit");
        let remove = gtk::Button::with_label("Remove");
        content.append(&label);
        content.append(&up);
        content.append(&down);
        content.append(&edit);
        content.append(&remove);
        row.set_child(Some(&content));
        list.append(&row);
        let parent_edit = parent.clone();
        let state_edit = state.clone();
        let path_edit = path.clone();
        let manager_edit = window.clone();
        let provider_edit = provider.clone();
        edit.connect_clicked(move |_| {
            open_provider_form(
                &parent_edit,
                &manager_edit,
                &state_edit,
                &path_edit,
                Some(provider_edit.clone()),
            )
        });
        for (button, delta) in [(&up, -1), (&down, 1)] {
            let parent_move = parent.clone();
            let state_move = state.clone();
            let path_move = path.clone();
            let manager_move = window.clone();
            let id_move = provider.id.clone();
            button.connect_clicked(move |_| {
                move_managed_provider(
                    &parent_move,
                    &manager_move,
                    &state_move,
                    &path_move,
                    &id_move,
                    delta,
                )
            });
        }
        let state_remove = state.clone();
        let parent_remove = parent.clone();
        let manager_remove = window.clone();
        let path_remove = path.clone();
        let id_remove = provider.id.clone();
        remove.connect_clicked(move |_| {
            let dialog = adw::MessageDialog::new(
                Some(&manager_remove),
                Some("Remove provider?"),
                Some(&format!("Remove {} and its models?", id_remove)),
            );
            dialog.add_response("cancel", "Cancel");
            dialog.add_response("remove", "Remove");
            dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            let state_after = state_remove.clone();
            let parent_after = parent_remove.clone();
            let path_after = path_remove.clone();
            let manager_after = manager_remove.clone();
            let id_after = id_remove.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "remove" {
                    return;
                }
                let _ = provider_manager::remove(&path_after, &id_after);
                let home_after = state_after.borrow().home.clone();
                let profiles_after = load_profiles(&home_after);
                {
                    let mut st = state_after.borrow_mut();
                    st.profiles = profiles_after;
                    st.current = 0;
                }
                refresh_profile_picker(&state_after);
                manager_after.close();
                let parent_defer = parent_after.clone();
                let state_defer = state_after.clone();
                gtk::glib::idle_add_local_once(move || {
                    show_provider_manager(&parent_defer, &state_defer)
                });
            });
            dialog.present();
        });
    }
    let state_add = state.clone();
    let path_add = path.clone();
    let parent_add = parent.clone();
    let manager_add = window.clone();
    add.connect_clicked(move |_| {
        open_provider_form(&parent_add, &manager_add, &state_add, &path_add, None)
    });
    let state_gateway = state.clone();
    let path_gateway = path.clone();
    let parent_gateway = parent.clone();
    let manager_gateway = window.clone();
    gateway.connect_clicked(move |_| {
        let preset = ManagedProvider {
            id: "openrouter".into(),
            display_name: "OpenRouter gateway".into(),
            base_url: "https://openrouter.ai/api/v1".into(),
            api: "openai-completions".into(),
            api_key_env: String::new(),
            key_present: false,
            models: vec![ManagedModel {
                id: "openrouter/auto".into(),
                name: "OpenRouter Auto".into(),
                context_window: Some(200000),
                max_tokens: Some(8192),
            }],
        };
        open_provider_form(
            &parent_gateway,
            &manager_gateway,
            &state_gateway,
            &path_gateway,
            Some(preset),
        );
    });
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&scroll));
    window.set_content(Some(&content));
    window.present();
}

fn show_about(parent: &impl IsA<gtk::Window>) {
    let dialog = adw::MessageDialog::new(Some(parent), Some("Altair"),
        Some(&format!("Version {}\nApplication ID: org.siriusos.Altair.Native\n\nOpenAI-compatible desktop harness client.", env!("CARGO_PKG_VERSION"))));
    dialog.add_response("close", "Close");
    dialog.present();
}

fn show_settings(parent: &impl IsA<gtk::Window>, state: &Rc<RefCell<AppState>>) {
    let window = gtk::Window::builder()
        .title("Altair settings")
        .transient_for(parent)
        .modal(true)
        .default_width(680)
        .default_height(680)
        .build();
    let header = adw::HeaderBar::new();
    let close = gtk::Button::with_label("Close");
    header.pack_end(&close);
    let page = adw::PreferencesPage::new();

    let appearance = adw::PreferencesGroup::new();
    appearance.set_title("Appearance");
    {
        // Built-in themes first, then whatever custom schemes are on disk.
        // The two are kept in one list so the row stays a single control.
        const BUILTINS: [(&str, Theme); 11] = [
            ("System", Theme::System),
            ("Light", Theme::Light),
            ("Dark", Theme::Dark),
            ("Golden Sand", Theme::GoldenSand),
            ("Xterm", Theme::Xterm),
            ("Dracula", Theme::Dracula),
            ("Nord", Theme::Nord),
            ("Catppuccin Frappe", Theme::CatppuccinFrappe),
            ("Everblush", Theme::Everblush),
            ("Horizon", Theme::Horizon),
            ("IR Black", Theme::IrBlack),
        ];
        let home = state.borrow().home.clone();
        let custom = harness_gtk::scheme::list_schemes(&custom_styles_dir(&home));
        let mut labels: Vec<&str> = BUILTINS.iter().map(|(name, _)| *name).collect();
        let custom_names: Vec<String> = custom.iter().map(|scheme| scheme.name.clone()).collect();
        labels.extend(custom_names.iter().map(String::as_str));
        let model = gtk::StringList::new(&labels);
        let row = adw::ComboRow::new();
        row.set_title("Theme");
        row.set_model(Some(&model));
        let selected = match state.borrow().theme {
            Theme::Custom => {
                let active = state.borrow().custom_theme.clone();
                custom
                    .iter()
                    .position(|scheme| Some(&scheme.id) == active.as_ref())
                    .map(|index| BUILTINS.len() + index)
                    .unwrap_or(0)
            }
            other => BUILTINS
                .iter()
                .position(|(_, theme)| *theme == other)
                .unwrap_or(0),
        };
        row.set_selected(selected as u32);
        let state_theme = state.clone();
        let custom_pick = custom.clone();
        let home_pick = home.clone();
        row.connect_selected_notify(move |row| {
            let index = row.selected() as usize;
            let (theme, custom_id) = match BUILTINS.get(index) {
                Some((_, theme)) => (*theme, None),
                None => match custom_pick.get(index - BUILTINS.len()) {
                    Some(scheme) => (Theme::Custom, Some(scheme.id.clone())),
                    None => (Theme::System, None),
                },
            };
            {
                let mut st = state_theme.borrow_mut();
                st.theme = theme;
                st.custom_theme = custom_id.clone();
            }
            apply_theme(theme, &home_pick, custom_id.as_deref());
            save_settings(&state_theme);
        });
        appearance.add(&row);

        // Custom themes: a row that creates a starter file, and one that opens
        // the folder, so authoring does not require knowing the path.
        let new_row = adw::ActionRow::new();
        new_row.set_title("New custom theme");
        new_row.set_subtitle("Create a starter scheme you can edit");
        let new_button = gtk::Button::with_label("Create");
        new_button.set_valign(gtk::Align::Center);
        new_button.add_css_class("flat");
        new_row.add_suffix(&new_button);
        new_row.set_activatable_widget(Some(&new_button));
        let home_new = home.clone();
        let parent_new = parent.clone();
        new_button.connect_clicked(move |_| {
            let dir = custom_styles_dir(&home_new);
            // A unique id keeps repeated clicks from colliding.
            let id = format!("custom-{}", std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
            match harness_gtk::scheme::write_starter_scheme(&dir, &id, "My Theme") {
                Ok(path) => {
                    let dialog = adw::MessageDialog::new(Some(&parent_new), Some("Theme created"),
                        Some(&format!("Edit {} and restart to see it in the list.\n\nSee docs/custom-themes.md for the format.", path.display())));
                    dialog.add_response("close", "Close");
                    dialog.present();
                }
                Err(error) => {
                    let dialog = adw::MessageDialog::new(Some(&parent_new), Some("Could not create the theme"), Some(&error.to_string()));
                    dialog.add_response("close", "Close");
                    dialog.present();
                }
            }
        });
        appearance.add(&new_row);

        let folder_row = adw::ActionRow::new();
        folder_row.set_title("Theme folder");
        folder_row.set_subtitle(&custom_styles_dir(&home).display().to_string());
        let folder_button = gtk::Button::with_label("Open");
        folder_button.set_valign(gtk::Align::Center);
        folder_button.add_css_class("flat");
        folder_row.add_suffix(&folder_button);
        folder_row.set_activatable_widget(Some(&folder_button));
        let home_folder = home.clone();
        folder_button.connect_clicked(move |_| {
            let dir = custom_styles_dir(&home_folder);
            let _ = std::fs::create_dir_all(&dir);
            let uri = format!("file://{}", dir.display());
            let _ =
                gtk::gio::AppInfo::launch_default_for_uri(&uri, gtk::gio::AppLaunchContext::NONE);
        });
        appearance.add(&folder_row);

        // Font family and point size, matching Vega's Appearance group.
        let font_model = gtk::StringList::new(&["System", "Sans", "Serif", "Monospace"]);
        let font_row = adw::ComboRow::new();
        font_row.set_title("Font");
        font_row.set_model(Some(&font_model));
        let home_font = state.borrow().home.clone();
        let saved_font = load_font_settings(&home_font);
        font_row.set_selected(match saved_font.0.as_str() {
            "Sans" => 1,
            "Serif" => 2,
            "Monospace" => 3,
            _ => 0,
        });
        let size_spin = gtk::SpinButton::with_range(10.0, 28.0, 1.0);
        size_spin.set_value(saved_font.1 as f64);
        size_spin.set_valign(gtk::Align::Center);
        let size_row = adw::ActionRow::new();
        size_row.set_title("Font size");
        size_row.set_subtitle("Point size for the chosen font");
        size_row.add_suffix(&size_spin);
        let family_of = |index: u32| match index {
            1 => "Sans",
            2 => "Serif",
            3 => "Monospace",
            _ => "System",
        };
        let font_row_clone = font_row.clone();
        let home_size = home_font.clone();
        size_spin.connect_value_changed(move |spin| {
            let family = family_of(font_row_clone.selected());
            apply_font_settings(&home_size, family, spin.value().round() as u32);
        });
        let size_spin_clone = size_spin.clone();
        let home_font_row = home_font.clone();
        font_row.connect_selected_notify(move |row| {
            let family = family_of(row.selected());
            apply_font_settings(
                &home_font_row,
                family,
                size_spin_clone.value().round() as u32,
            );
        });
        appearance.add(&font_row);
        appearance.add(&size_row);

        // Text scale, matching Vega's Appearance group.
        let zoom_model = gtk::StringList::new(&["80%", "90%", "100%", "110%", "120%"]);
        let zoom_row = adw::ComboRow::new();
        zoom_row.set_title("Text size");
        zoom_row.set_subtitle("Scale text in this app");
        zoom_row.set_model(Some(&zoom_model));
        let current_zoom = state.borrow().zoom;
        zoom_row.set_selected(match current_zoom {
            80 => 0,
            90 => 1,
            110 => 3,
            120 => 4,
            _ => 2,
        });
        let state_zoom = state.clone();
        zoom_row.connect_selected_notify(move |row| {
            let percent = match row.selected() {
                0 => 80,
                1 => 90,
                3 => 110,
                4 => 120,
                _ => 100,
            };
            state_zoom.borrow_mut().zoom = percent;
            apply_zoom(percent);
            save_settings(&state_zoom);
        });
        appearance.add(&zoom_row);
    }

    let account = adw::PreferencesGroup::new();
    account.set_title("Account");
    {
        let st = state.borrow();
        let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
        let spec = profile_provider(&entry.profile);
        let row = adw::ActionRow::new();
        row.set_title("Profile");
        row.set_subtitle(&format!(
            "{} · {} · {}",
            entry.name, spec.label, entry.profile.model
        ));
        account.add(&row);
        let key = adw::ActionRow::new();
        key.set_title("API key");
        let key_required = entry.profile.api_key_env.is_some() || spec.key_env.is_some();
        key.set_subtitle(if !key_required {
            "not required"
        } else if profile_key(&entry.profile).is_some() {
            "ready"
        } else {
            "missing — add it to ~/.config/sirius-harness/secrets.env"
        });
        account.add(&key);
    }

    let behavior = adw::PreferencesGroup::new();
    behavior.set_title("Behavior");
    {
        let st = state.borrow();
        let current = st
            .reasoning_override
            .clone()
            .or_else(|| st.profiles[st.current].profile.reasoning_effort.clone())
            .unwrap_or_else(|| "default".into());
        let reasoning = adw::ActionRow::new();
        reasoning.set_title("Reasoning effort");
        let combo = gtk::ComboBoxText::new();
        for (id, label) in [
            ("default", "Default"),
            ("low", "Low"),
            ("high", "High"),
            ("max", "Max"),
        ] {
            combo.append(Some(id), label);
        }
        combo.set_active_id(Some(&current));
        combo.set_valign(gtk::Align::Center);
        let state_reasoning = state.clone();
        combo.connect_changed(move |combo| {
            let id = combo.active_id().unwrap_or_else(|| "default".into());
            state_reasoning.borrow_mut().reasoning_override = if id == "default" {
                None
            } else {
                Some(id.to_string())
            };
            save_settings(&state_reasoning);
        });
        reasoning.add_suffix(&combo);
        behavior.add(&reasoning);

        let policy = adw::ActionRow::new();
        policy.set_title("Default session permission");
        policy.set_subtitle("Read Only inspects; Workspace write edits here; Full Access uses host tools after confirmation.");
        let combo = gtk::ComboBoxText::new();
        for (id, label) in [
            ("read-only", "Read Only"),
            ("write", "Workspace write (default)"),
            ("full", "Full Access"),
        ] {
            combo.append(Some(id), label);
        }
        let full_active = st.policy_override == Some(ToolPolicy::Full) && !st.workspace_write;
        let current = if st.workspace_write || full_active {
            "write"
        } else {
            st.policy_override
                .map(|value| value.label())
                .unwrap_or_else(|| {
                    st.profiles[st.current]
                        .profile
                        .tool_policy
                        .as_deref()
                        .unwrap_or("read-only")
                })
        };
        combo.set_active_id(Some(current));
        combo.set_valign(gtk::Align::Center);
        block_combo_scroll(&combo);
        let state_policy = state.clone();
        let previous = current.to_string();
        let dialog_window = window.clone();
        let guard = Rc::new(Cell::new(false));
        combo.connect_changed(move |combo| {
            if guard.get() { return; }
            let id = combo.active_id().unwrap_or_else(|| "read-only".into());
            if id == "full" {
                guard.set(true);
                combo.set_active_id(Some(&previous));
                guard.set(false);
                let dialog = adw::MessageDialog::new(Some(&dialog_window), Some("Enable Full Access?"), Some("Full Access allows host-level tools and tools outside the selected workspace. Only enable it for a session you trust."));
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("enable", "Accept risk");
                dialog.set_response_appearance("enable", adw::ResponseAppearance::Destructive);
                let state_permission = state_policy.clone();
                let dialog_combo = combo.clone();
                let dialog_guard = guard.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "enable" {
                        dialog_guard.set(true);
                        dialog_combo.set_active_id(Some("full"));
                        dialog_guard.set(false);
                        let mut st = state_permission.borrow_mut();
                        st.policy_override = Some(ToolPolicy::Full);
                        st.workspace_write = false;
                        drop(st);
                        save_settings(&state_permission);
                    }
                });
                dialog.present();
                return;
            }
            let mut st = state_policy.borrow_mut();
            st.workspace_write = id == "write";
            st.policy_override = Some(if id == "write" || id == "full" { ToolPolicy::Full } else { ToolPolicy::ReadOnly });
            drop(st);
            save_settings(&state_policy);
        });
        policy.add_suffix(&combo);
        behavior.add(&policy);
        if full_active {
            let note = adw::ActionRow::new();
            note.set_title("Full Access is active for this session");
            note.set_subtitle(
                "It is not saved as the default. Choose Full Access again to re-enable it.",
            );
            behavior.add(&note);
        }

        let work_row = adw::ActionRow::new();
        work_row.set_title("Work details");
        work_row.set_subtitle("Compact hides work; Standard collapses it; Detailed shows steps; Verbose shows full tool I/O.");
        let work_combo = gtk::ComboBoxText::new();
        for (id, label) in [
            ("compact", "Compact"),
            ("standard", "Standard"),
            ("detailed", "Detailed (default)"),
            ("verbose", "Verbose"),
        ] {
            work_combo.append(Some(id), label);
        }
        work_combo.set_active_id(Some(match st.work_detail {
            WorkDetail::Compact => "compact",
            WorkDetail::Standard => "standard",
            WorkDetail::Detailed => "detailed",
            WorkDetail::Verbose => "verbose",
        }));
        work_combo.set_valign(gtk::Align::Center);
        block_combo_scroll(&work_combo);
        let state_work = state.clone();
        work_combo.connect_changed(move |combo| {
            state_work.borrow_mut().work_detail = combo
                .active_id()
                .as_deref()
                .and_then(WorkDetail::parse)
                .unwrap_or_default();
            save_settings(&state_work);
        });
        work_row.add_suffix(&work_combo);
        behavior.add(&work_row);

        let collapse_row = adw::ActionRow::new();
        collapse_row.set_title("Collapse work details");
        collapse_row.set_subtitle("On completion closes work when the answer finishes; On next message keeps it open until you send again.");
        let collapse_combo = gtk::ComboBoxText::new();
        for (id, label) in [("completion", "On completion"), ("next", "On next message")] {
            collapse_combo.append(Some(id), label);
        }
        collapse_combo.set_active_id(Some(&st.collapse_work));
        collapse_combo.set_valign(gtk::Align::Center);
        block_combo_scroll(&collapse_combo);
        let state_collapse = state.clone();
        collapse_combo.connect_changed(move |combo| {
            state_collapse.borrow_mut().collapse_work = combo
                .active_id()
                .unwrap_or_else(|| "completion".into())
                .to_string();
            save_settings(&state_collapse);
        });
        collapse_row.add_suffix(&collapse_combo);
        behavior.add(&collapse_row);

        let help = adw::ExpanderRow::new();
        help.set_title("What these mean");
        for (title, text) in [
            ("Read Only", "Inspect files and answer questions. Cannot edit files or run commands."),
            ("Workspace write", "Edit files and run commands inside the selected workspace. Host bash, MCP, and plugin tools stay disabled."),
            ("Full Access", "Host commands, MCP/plugin tools, and files outside the workspace. Session-only and requires confirmation. Does not change the model, provider, context, or API credentials."),
            ("Compact", "Show only the final answer; hide reasoning and tool steps."),
            ("Standard", "Show a collapsed work summary that you can expand."),
            ("Detailed", "Show reasoning and tool steps while the answer is produced."),
            ("Verbose", "Show full tool inputs and outputs."),
            ("On completion", "Close work details when the response finishes."),
            ("On next message", "Keep work details open until you send the next message."),
        ] {
            let row = adw::ActionRow::new();
            row.set_title(title);
            row.set_subtitle(text);
            help.add_row(&row);
        }
        behavior.add(&help);
    }

    let skills = adw::PreferencesGroup::new();
    skills.set_title("Skills");
    let state_skills = state.clone();
    for (name, _) in state_skills.borrow().skills.clone() {
        let row = adw::ActionRow::new();
        row.set_title(&name);
        let toggle = gtk::Switch::new();
        toggle.set_active(!state_skills.borrow().disabled_skills.contains(&name));
        toggle.set_valign(gtk::Align::Center);
        let state_toggle = state_skills.clone();
        let skill_name = name.clone();
        toggle.connect_active_notify(move |toggle| {
            let mut st = state_toggle.borrow_mut();
            if toggle.is_active() {
                st.disabled_skills.remove(&skill_name);
            } else {
                st.disabled_skills.insert(skill_name.clone());
            }
            drop(st);
            save_settings(&state_toggle);
        });
        row.add_suffix(&toggle);
        row.set_activatable_widget(Some(&toggle));
        skills.add(&row);
    }
    if state_skills.borrow().skills.is_empty() {
        let row = adw::ActionRow::new();
        row.set_title("No skills found");
        skills.add(&row);
    }

    let plugins_group = adw::PreferencesGroup::new();
    plugins_group.set_title("Plugins");
    let state_plugins = state.clone();
    let plugin_list: Vec<Plugin> = state_plugins.borrow().plugins.as_ref().clone();
    for plugin in plugin_list {
        let row = adw::ActionRow::new();
        row.set_title(&plugin.name);
        row.set_subtitle(&plugin.description);
        let toggle = gtk::Switch::new();
        toggle.set_active(
            !state_plugins
                .borrow()
                .disabled_plugins
                .contains(&plugin.name),
        );
        toggle.set_valign(gtk::Align::Center);
        let state_toggle = state_plugins.clone();
        let plugin_name = plugin.name.clone();
        toggle.connect_active_notify(move |toggle| {
            let mut st = state_toggle.borrow_mut();
            if toggle.is_active() {
                st.disabled_plugins.remove(&plugin_name);
            } else {
                st.disabled_plugins.insert(plugin_name.clone());
            }
            drop(st);
            save_settings(&state_toggle);
        });
        row.add_suffix(&toggle);
        row.set_activatable_widget(Some(&toggle));
        plugins_group.add(&row);
    }
    if state_plugins.borrow().plugins.is_empty() {
        let row = adw::ActionRow::new();
        row.set_title("No installed plugins");
        plugins_group.add(&row);
    }

    let mcp = adw::PreferencesGroup::new();
    mcp.set_title("MCP servers");
    {
        let st = state.borrow();
        for server in st.mcp_servers.iter() {
            let row = adw::ActionRow::new();
            row.set_title(&server.name);
            row.set_subtitle(&format!(
                "{} · {} tools · {}",
                server.transport_name(),
                server.tools.len(),
                server.state()
            ));
            mcp.add(&row);
        }
        for failure in &st.mcp_failures {
            let row = adw::ActionRow::new();
            row.set_title(&failure.name);
            row.set_subtitle(&failure.error);
            mcp.add(&row);
        }
        if st.mcp_servers.is_empty() && st.mcp_failures.is_empty() {
            let row = adw::ActionRow::new();
            row.set_title("No MCP servers");
            row.set_subtitle("~/.config/altair/mcp.json");
            mcp.add(&row);
        }
    }

    let about_group = adw::PreferencesGroup::new();
    about_group.set_title("About");
    let about = adw::ActionRow::new();
    about.set_title("Altair");
    about.set_subtitle(&format!(
        "Version {}\nApplication ID: org.siriusos.Altair.Native",
        env!("CARGO_PKG_VERSION")
    ));
    about.set_subtitle_selectable(true);
    about_group.add(&about);
    page.add(&about_group);

    let providers_group = adw::PreferencesGroup::new();
    providers_group.set_title("Model providers");
    let provider_row = adw::ActionRow::new();
    provider_row.set_title("Custom providers");
    provider_row.set_subtitle("Add OpenAI-compatible endpoints, models, and API keys. Keys are stored in the desktop keychain.");
    let manage_providers = gtk::Button::with_label("Manage");
    provider_row.add_suffix(&manage_providers);
    providers_group.add(&provider_row);
    let window_providers = window.clone();
    let state_providers = state.clone();
    manage_providers
        .connect_clicked(move |_| show_provider_manager(&window_providers, &state_providers));
    page.add(&providers_group);
    page.add(&account);
    page.add(&appearance);
    page.add(&behavior);
    page.add(&skills);
    page.add(&plugins_group);
    page.add(&mcp);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&page)
        .vexpand(true)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    window.set_child(Some(&toolbar));
    let close_window = window.clone();
    close.connect_clicked(move |_| close_window.close());
    window.present();
}

fn main() -> anyhow::Result<()> {
    std::env::set_var("HARNESS_APP_PROFILE", "altair");
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let home_start = home.clone();
    // "Home" must mean the user's home, not whatever directory the app was
    // launched from. Using current_dir made the built-in workspace disappear
    // when the desktop launched the app from somewhere else.
    let base = home.clone();
    let data_dir = harness_engine::data_root();
    let profiles = load_profiles(&home);
    if profiles.is_empty() {
        anyhow::bail!("no Altair profiles found");
    }
    let saved = load_settings(&home);
    let current = saved
        .profile
        .as_ref()
        .and_then(|name| profiles.iter().position(|entry| entry.name == *name))
        .unwrap_or(0);
    let runtime = Arc::new(Runtime::new()?);
    let workspaces = runtime
        .block_on(workspaces::list(&data_dir, &base))
        .unwrap_or_else(|_| vec![workspaces::home_workspace(&base)]);
    let home_workspace = workspaces::home_workspace(&base);
    // Altair always opens on "All workspaces". The picker filters chats that are
    // already on disk, and restoring a saved filter is what made history look
    // lost: only chats filed under the restored workspace were listed, so a
    // chat tagged with any other workspace (or one whose id no longer resolves)
    // was invisible on launch. The saved workspace is still honoured as the
    // working directory, so new chats keep going where the user left off.
    let workspace = saved
        .workspace
        .as_deref()
        .and_then(|id| workspaces.iter().find(|item| item.id == id))
        .cloned()
        .unwrap_or_else(|| home_workspace.clone());
    // Restore the concrete workspace when it still exists. "All workspaces"
    // remains a choice, and a stale id falls back to it rather than hiding the
    // whole history.
    let workspace_id = if workspaces.iter().any(|item| item.id == workspace.id) {
        workspace.id.clone()
    } else {
        ALL_WORKSPACES.to_string()
    };
    let sessions = runtime
        .block_on(session::list_sessions(&data_dir))
        .map(|(items, _)| items)
        .unwrap_or_default();
    let mcp_path = home.join(".config/altair/mcp.json");
    let mcp = if mcp_path.is_file() {
        runtime
            .block_on(harness_engine::mcp::load(&mcp_path))
            .unwrap_or_default()
    } else {
        harness_engine::mcp::McpLoad::default()
    };
    let skills = harness_engine::agent::load_skills(Path::new(&workspace.path));
    let installed_plugins = Arc::new(plugins::load_installed().unwrap_or_default());
    let (tx, rx) = unbounded_channel();
    let state = Rc::new(RefCell::new(AppState {
        runtime: runtime.clone(),
        home: home.clone(),
        base: base.clone(),
        data_dir,
        profiles,
        current,
        profile_combo: None,
        profile_refreshing: false,
        workspaces,
        workspace_id,
        workspace: PathBuf::from(&workspace.path),
        sessions,
        session: None,
        search: String::new(),
        busy: false,
        cancel: None,
        task: None,
        tx,
        rx: Some(rx),
        tool_rows: Vec::new(),
        tool_names: Vec::new(),
        reasoning_row: None,
        response_start: None,
        approval_session: false,
        attachments: Vec::new(),
        images: Vec::new(),
        selected: HashSet::new(),
        mcp_servers: Arc::new(mcp.servers),
        mcp_failures: mcp.failures,
        plugins: installed_plugins,
        skills,
        disabled_skills: saved.disabled_skills.into_iter().collect(),
        disabled_plugins: saved.disabled_plugins.into_iter().collect(),
        last_usage: None,
        reasoning_override: saved.reasoning.clone(),
        policy_override: match saved.policy.as_deref() {
            Some("write") | Some("full") => Some(ToolPolicy::Full),
            Some("read-only") | Some("read") => Some(ToolPolicy::ReadOnly),
            Some(other) => ToolPolicy::parse(other),
            None => Some(ToolPolicy::Full),
        },
        workspace_write: saved
            .policy
            .as_deref()
            .map(|value| value == "write")
            .unwrap_or(true),
        work_detail: saved
            .work_detail
            .as_deref()
            .and_then(WorkDetail::parse)
            .unwrap_or_default(),
        collapse_work: saved
            .collapse_work
            .unwrap_or_else(|| "completion".to_string()),
        theme: parse_theme_value(saved.theme.as_deref()).0,
        custom_theme: parse_theme_value(saved.theme.as_deref()).1,
        zoom: saved.zoom.unwrap_or(100).clamp(80, 120),
        composer_height: saved.composer_height.unwrap_or(160).clamp(96, 1200),
    }));

    gtk::glib::set_application_name("Altair");
    gtk::glib::set_prgname(Some("altair-native"));
    let app = adw::Application::builder()
        .application_id("org.siriusos.Altair.Native")
        .build();
    app.connect_activate(move |app| {
        // GTK is only initialised once the application runs, so the zoom has
        // to be applied here rather than before `app.run()`.
        apply_zoom(state.borrow().zoom);
        apply_scrollbar_style();
        // Restore the saved font, which otherwise reset on every launch.
        let (family, size) = load_font_settings(&home_start);
        apply_font_settings(&home_start, &family, size);
        let window = adw::ApplicationWindow::builder().application(app).title("Altair").default_width(1100).default_height(740).build();
        // With the action row on its own line, 700px keeps all five buttons
        // visible; the header collapses into overflow before this point.
        window.set_size_request(700, -1);
        let header = adw::HeaderBar::new();
        let sidebar_toggle = gtk::ToggleButton::new();
        sidebar_toggle.set_icon_name("sidebar-show-symbolic");
        sidebar_toggle.set_active(true);
        sidebar_toggle.set_tooltip_text(Some("Toggle chat sidebar"));
        header.pack_start(&sidebar_toggle);
        let chat_title = gtk::Label::new(Some("New chat"));
        chat_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        chat_title.set_max_width_chars(36);
        header.set_title_widget(Some(&chat_title));
        let workspace_label = gtk::Label::new(Some("Workspace"));
        workspace_label.add_css_class("dim-label");
        header.pack_start(&workspace_label);
        let workspace_combo = gtk::ComboBoxText::new();
        workspace_combo.append(Some(ALL_WORKSPACES), "All workspaces");
        for item in &state.borrow().workspaces { workspace_combo.append(Some(&item.id), &item.name); }
        workspace_combo.set_active_id(Some(&state.borrow().workspace_id));
        header.pack_start(&workspace_combo);
        let add_workspace = gtk::Button::from_icon_name("folder-new-symbolic");
        add_workspace.set_tooltip_text(Some("Add an existing folder as a workspace"));
        header.pack_start(&add_workspace);
        let remove_workspace = gtk::Button::from_icon_name("user-trash-symbolic");
        remove_workspace.set_tooltip_text(Some("Remove the selected workspace"));
        {
            let st = state.borrow();
            let can_remove = st.workspace_id != ALL_WORKSPACES
                && st.workspaces.iter().any(|item| item.id == st.workspace_id && !item.builtin);
            remove_workspace.set_sensitive(can_remove);
        }
        header.pack_start(&remove_workspace);
        let new_chat = gtk::Button::from_icon_name("list-add-symbolic");
        new_chat.set_tooltip_text(Some("New chat"));
        header.pack_start(&new_chat);
        let header_actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        header.pack_end(&header_actions);
        let mcp_button = gtk::Button::with_label("MCP");
        let tools_button = gtk::Button::with_label("Tools");
        let providers_button = gtk::Button::with_label("Providers");
        let provider_button = gtk::Button::with_label("Provider");
        let export_selected = gtk::Button::with_label("Export");
        let export_format = gtk::ComboBoxText::new();
        for (id, label) in [("md", "Markdown"), ("json", "JSON"), ("html", "HTML"), ("txt", "Text")] { export_format.append(Some(id), label); }
        export_format.set_active_id(Some("md"));
        let settings = gtk::Button::from_icon_name("emblem-system-symbolic");
        settings.set_tooltip_text(Some("Altair settings"));
        let about_button = gtk::Button::from_icon_name("help-about-symbolic");
        about_button.set_tooltip_text(Some(&format!("About Altair {}", env!("CARGO_PKG_VERSION"))));
        header_actions.append(&export_selected);
        header_actions.append(&providers_button);
        header_actions.append(&mcp_button);
        header_actions.append(&tools_button);
        header_actions.append(&about_button);
        header_actions.append(&settings);
        header_actions.append(&provider_button);
        harness_gtk::overflow::install(&window, &header_actions, vec![
            export_selected.clone().upcast(), providers_button.clone().upcast(), mcp_button.clone().upcast(),
            tools_button.clone().upcast(), about_button.clone().upcast(), settings.clone().upcast(),
            provider_button.clone().upcast(),
        ], 1050, None);
        let state_settings = state.clone(); let window_settings = window.clone();
        settings.connect_clicked(move |_| show_settings(&window_settings, &state_settings));
        let window_about = window.clone();
        about_button.connect_clicked(move |_| show_about(&window_about));
        let state_providers_button = state.clone(); let window_providers_button = window.clone();
        providers_button.connect_clicked(move |_| show_provider_manager(&window_providers_button, &state_providers_button));

        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar.set_width_request(270); sidebar.set_size_request(270, -1);
        let heading = gtk::Label::new(Some("Chats"));
        heading.set_xalign(0.0);
        heading.set_margin_start(10); heading.set_margin_top(8);
        sidebar.append(&heading);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Search chats…"));
        search.set_margin_start(8); search.set_margin_end(8); search.set_margin_bottom(4);
        sidebar.append(&search);
        let chat_action_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let select_all = gtk::Button::with_label("All");
        let rename_chat = gtk::Button::with_label("Rename");
        let pin_chat = gtk::Button::with_label("Pin");
        let delete_chat = gtk::Button::with_label("Delete");
        for button in [&select_all, &rename_chat, &pin_chat, &delete_chat] { button.add_css_class("flat"); chat_action_row.append(button); }
        sidebar.append(&chat_action_row);
        let session_list = gtk::ListBox::new();
        session_list.add_css_class("navigation-sidebar");
        session_list.set_selection_mode(gtk::SelectionMode::Multiple);
        let session_scroll = gtk::ScrolledWindow::builder().child(&session_list).vexpand(true).build();
        sidebar.append(&session_scroll);

        let provider_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        provider_line.set_margin_top(6); provider_line.set_margin_bottom(6); provider_line.set_margin_start(12); provider_line.set_margin_end(12);
        let profile_combo = gtk::ComboBoxText::new();
        for entry in &state.borrow().profiles { profile_combo.append_text(&entry.name); }
        profile_combo.set_active(Some(state.borrow().current as u32));
        state.borrow_mut().profile_combo = Some(profile_combo.clone());
        let provider_label = gtk::Label::new(None); provider_label.add_css_class("dim-label");
        let key_label = gtk::Label::new(None); key_label.add_css_class("dim-label");
        provider_line.append(&gtk::Label::new(Some("Profile"))); provider_line.append(&profile_combo); provider_line.append(&provider_label); provider_line.append(&key_label);

        let chat_view = ChatView::new();
        register_chat_view(&chat_view);
        let chat = chat_view.text.clone();
        // Left click on a file path opens it with the default application.
        // The view is not editable, so it does not take focus on click and the
        // gesture needs to run in the capture phase to see the press at all.
        let path_click = gtk::GestureClick::new();
        path_click.set_button(1);
        path_click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let chat_paths = chat_view.clone();
        let chat_click = chat.clone();
        path_click.connect_pressed(move |gesture, _, x, y| {
            let (bx, by) = chat_click.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            if let Some(iter) = chat_click.iter_at_location(bx, by) {
                if chat_paths.open_path_at(iter.offset()) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        chat.add_controller(path_click);

        // Right click on a path offers open, reveal, and copy.
        let path_menu = gtk::GestureClick::new();
        path_menu.set_button(3);
        path_menu.set_propagation_phase(gtk::PropagationPhase::Capture);
        let menu_paths = chat_view.clone();
        let menu_chat = chat.clone();
        path_menu.connect_pressed(move |gesture, _, x, y| {
            let (bx, by) = menu_chat.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            if let Some(iter) = menu_chat.iter_at_location(bx, by) {
                if menu_paths.path_menu_at(&menu_chat, iter.offset(), x, y) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        chat.add_controller(path_menu);
        // Styling for the path widgets. GTK text areas keep an I-beam cursor
        // over links by convention, so no cursor is set.
        chat_view.attach_path_style();
        chat.set_top_margin(10);
        chat.set_left_margin(12);
        chat.set_right_margin(12);
        let chat_scroll = gtk::ScrolledWindow::builder().child(&chat).vexpand(true).build();
        chat_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Always);
        // Overlay scrolling hides the bar until you scroll, which is why the
        // chat appeared to have none. A reserved bar is always visible.
        chat_scroll.set_overlay_scrolling(false);
        chat_scroll.set_margin_start(12);
        chat_view.attach_scroll(&chat_scroll);
        let tools = chat_view.tools.clone();
        let input = sourceview5::View::new();
        let source_buffer = sourceview5::Buffer::new(None);
        input.set_buffer(Some(&source_buffer));
        input.set_wrap_mode(gtk::WrapMode::WordChar);
        input.set_top_margin(8); input.set_bottom_margin(8); input.set_left_margin(8); input.set_right_margin(8);
        input.set_vexpand(true);
        input.set_valign(gtk::Align::Fill);
        // The composer is resizable through the vertical handle below, so the
        // input must be allowed to fill it instead of stopping at 160 px.
        input.set_hexpand(true);
        // GtkSourceView reports a wide natural width; allow the composer to
        // shrink so the action group is never pushed off-screen.
        input.set_size_request(1, -1);
        let input_scroll = gtk::ScrolledWindow::builder().child(&input).min_content_height(72).build();
        input_scroll.set_size_request(1, -1);
        input_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        input_scroll.set_hexpand(true);
        input_scroll.set_vexpand(true);
        input_scroll.set_valign(gtk::Align::Fill);
        input_scroll.set_propagate_natural_height(false);
        // Let the prompt shrink instead of clipping the actions when the
        // window is narrowed.
        input_scroll.set_min_content_width(0);
        input_scroll.set_propagate_natural_width(false);
        let send = gtk::Button::with_label("Send"); send.add_css_class("suggested-action");
        let send_key = send.clone();
        let key = gtk::EventControllerKey::new();
        key.connect_key_pressed(move |_, keyval, _, state| {
            if keyval == gtk::gdk::Key::Return && !state.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                send_key.emit_clicked();
                gtk::glib::Propagation::Stop
            } else {
                gtk::glib::Propagation::Proceed
            }
        });
        input.add_controller(key);
        let stop = gtk::Button::with_label("Stop"); stop.set_sensitive(false);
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
        input.set_extra_menu(Some(&spell_adapter.menu_model()));
        input.insert_action_group("spelling", Some(&spell_adapter));
        let emoji = gtk::MenuButton::new(); emoji.set_label("Emoji");
        let emoji_popover = gtk::Popover::new(); let emoji_box = gtk::Grid::new();
        for (index, value) in ["😀", "😄", "😁", "😂", "🤣", "😊", "😍", "🤔", "👍", "👎", "👏", "🙏", "❤️", "🔥", "✅", "❌", "⚠️", "💡", "📌", "🚀", "🎉", "👀", "💬", "📎"].into_iter().enumerate() {
            let button = gtk::Button::with_label(value); button.add_css_class("flat");
            let buffer = source_buffer.clone(); let popover = emoji_popover.clone();
            button.connect_clicked(move |_| { let mut iter = buffer.iter_at_mark(&buffer.get_insert()); buffer.insert(&mut iter, value); popover.popdown(); });
            emoji_box.attach(&button, (index % 8) as i32, (index / 8) as i32, 1, 1);
        }
        emoji_popover.set_child(Some(&emoji_box)); emoji.set_popover(Some(&emoji_popover));
        let spell = gtk::ToggleButton::with_label("Spell");
        spell.set_active(spell_available);
        if spell_available { spell.add_css_class("suggested-action"); }
        if !spell_available { spell.set_sensitive(false); spell.set_tooltip_text(Some("No libspelling dictionary is available")); }
        let spell_toggle_adapter = spell_adapter.clone(); let spell_toggle_button = spell.clone();
        spell.connect_toggled(move |button| {
            spell_toggle_adapter.set_enabled(button.is_active());
            if button.is_active() { spell_toggle_button.add_css_class("suggested-action"); } else { spell_toggle_button.remove_css_class("suggested-action"); }
        });
        let context = gtk::GestureClick::new();
        context.set_button(3);
        context.set_propagation_phase(gtk::PropagationPhase::Capture);
        let context_input = input.clone();
        let context_buffer = source_buffer.clone();
        let context_adapter = spell_adapter.clone();
        context.connect_pressed(move |_, _, x, y| {
            // The gesture reports widget coordinates; iter_at_location expects
            // buffer coordinates. Without this conversion the top margin and
            // padding offset the hit test, so the cursor lands a line above
            // the word that was clicked.
            let (bx, by) = context_input.window_to_buffer_coords(
                gtk::TextWindowType::Widget,
                x as i32,
                y as i32,
            );
            if let Some(iter) = context_input.iter_at_location(bx, by) {
                let inside_selection = context_buffer.selection_bounds()
                    .map(|(start, end)| iter.offset() >= start.offset() && iter.offset() <= end.offset())
                    .unwrap_or(false);
                if !inside_selection {
                    context_buffer.place_cursor(&iter);
                }
                let _ = &context_adapter;
            }
        });
        input.add_controller(context);
        let status = gtk::Label::new(Some("ready")); status.set_xalign(0.0); status.add_css_class("dim-label");
        status.set_margin_start(12);

        let state_rename_chat = state.clone(); let list_rename_chat = session_list.clone(); let window_rename_chat = window.clone();
        rename_chat.connect_clicked(move |_| {
            let Some(row) = list_rename_chat.selected_row() else { return; };
            let id = row.widget_name().to_string();
            let initial = state_rename_chat.borrow().sessions.iter().find(|item| item.id == id).map(|item| item.title.clone()).unwrap_or_default();
            let state_prompt = state_rename_chat.clone(); let list_prompt = list_rename_chat.clone();
            prompt_text(&window_rename_chat, "Rename chat", &initial, move |name| {
                let (runtime, data) = { let st = state_prompt.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                update_session_meta(&runtime, &data, &id, Some(name.clone()), None);
                if let Some(item) = state_prompt.borrow_mut().sessions.iter_mut().find(|item| item.id == id) { item.title = name; }
                refresh_sessions(&state_prompt, &list_prompt);
            });
        });

        let state_pin_chat = state.clone(); let list_pin_chat = session_list.clone();
        pin_chat.connect_clicked(move |_| {
            let Some(row) = list_pin_chat.selected_row() else { return; };
            let id = row.widget_name().to_string();
            let target = state_pin_chat.borrow().sessions.iter().find(|item| item.id == id).map(|item| !item.pinned).unwrap_or(true);
            let (runtime, data) = { let st = state_pin_chat.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
            update_session_meta(&runtime, &data, &id, None, Some(target));
            if let Some(item) = state_pin_chat.borrow_mut().sessions.iter_mut().find(|item| item.id == id) { item.pinned = target; }
            refresh_sessions(&state_pin_chat, &list_pin_chat);
        });

        let state_delete_chat = state.clone(); let list_delete_chat = session_list.clone(); let window_delete_chat = window.clone();
        let chat_delete = chat.clone(); let tools_delete = tools.clone(); let title_delete = chat_title.clone(); let status_delete = status.clone();
        delete_chat.connect_clicked(move |_| {
            let ids: Vec<String> = {
                let st = state_delete_chat.borrow();
                if !st.selected.is_empty() {
                    st.selected.iter().cloned().collect()
                } else if let Some(row) = list_delete_chat.selected_row() {
                    vec![row.widget_name().to_string()]
                } else {
                    Vec::new()
                }
            };
            if ids.is_empty() {
                status_delete.set_text("select one or more chats first");
                return;
            }
            let message = if ids.len() == 1 { "This moves the chat to trash.".to_string() } else { format!("This moves {} chats to trash.", ids.len()) };
            let dialog = adw::MessageDialog::new(Some(&window_delete_chat), Some("Delete chats?"), Some(&message));
            dialog.add_response("cancel", "Cancel"); dialog.add_response("delete", "Delete");
            dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            let state_delete = state_delete_chat.clone(); let list_delete = list_delete_chat.clone();
            let chat_delete = chat_delete.clone(); let tools_delete = tools_delete.clone(); let title_delete = title_delete.clone(); let status_delete = status_delete.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "delete" { return; }
                let (runtime, data) = { let st = state_delete.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
                let mut current_deleted = false;
                for id in &ids {
                    if let Ok(session) = runtime.block_on(Session::open(&data, id)) { let _ = runtime.block_on(session.trash(&data)); }
                    if state_delete.borrow().session.as_deref() == Some(id.as_str()) { current_deleted = true; }
                }
                let mut st = state_delete.borrow_mut();
                st.sessions.retain(|item| !ids.contains(&item.id));
                for id in &ids { st.selected.remove(id); }
                if current_deleted { st.session = None; }
                drop(st);
                if current_deleted {
                    chat_delete.buffer().set_text("");
                    while let Some(child) = tools_delete.first_child() { tools_delete.remove(&child); }
                    title_delete.set_text("New chat"); status_delete.set_text("ready");
                }
                status_delete.set_text(&format!("deleted {} chat(s)", ids.len()));
                refresh_sessions(&state_delete, &list_delete);
            });
            dialog.present();
        });

        let copy_chat = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy_chat.add_css_class("flat");
        copy_chat.set_tooltip_text(Some("Copy chat"));
        let chat_copy = chat.clone();
        copy_chat.connect_clicked(move |_| {
            let buffer = chat_copy.buffer();
            let content = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
            if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&content); }
        });
        let input_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        input_row.set_margin_top(6); input_row.set_margin_bottom(10); input_row.set_margin_start(12); input_row.set_margin_end(12);
        send.set_valign(gtk::Align::Center); stop.set_valign(gtk::Align::Center);
        send.set_size_request(-1, 34); stop.set_size_request(-1, 34);
        input_row.append(&input_scroll);
        let actions_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions_row.set_margin_start(12); actions_row.set_margin_end(12); actions_row.set_margin_bottom(6);
        actions_row.set_halign(gtk::Align::End);
        actions_row.append(&send); actions_row.append(&stop); actions_row.append(&emoji); actions_row.append(&spell); actions_row.append(&copy_chat);
        actions_row.set_visible(true);
        {
            let row = actions_row.clone();
            window.add_tick_callback(move |window, _clock| {
                row.set_halign(if window.width() < 1050 { gtk::Align::Start } else { gtk::Align::End });
                gtk::glib::ControlFlow::Continue
            });
        }
        let attach_text = gtk::Button::with_label("Attach");
        let attach_image = gtk::Button::with_label("Image");
        let attachment_label = gtk::Label::new(None);
        attachment_label.set_xalign(0.0); attachment_label.add_css_class("dim-label"); attachment_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let attachment_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        attachment_bar.set_margin_start(12); attachment_bar.set_margin_end(12);
        attachment_bar.append(&attach_text); attachment_bar.append(&attach_image); attachment_bar.append(&attachment_label);
        input_row.set_vexpand(false);
        let composer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        composer.set_vexpand(true);
        composer.append(&attachment_bar); composer.append(&actions_row); composer.append(&input_row);
        let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bottom.set_vexpand(true);
        bottom.append(&status); bottom.append(&composer);
        let chat_pane = gtk::Paned::new(gtk::Orientation::Vertical);
        chat_pane.set_start_child(Some(&chat_scroll));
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
        // Keep the composer's height stable when the window is resized, not a
        // fixed pixel position from the top. A fixed position made the top
        // transcript huge and the prompt tiny on shorter windows.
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
            if changed { save_settings(&state_pane); }
        });
        let chat_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        chat_box.append(&provider_line); chat_box.append(&chat_pane);

        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.set_start_child(Some(&sidebar)); split.set_end_child(Some(&chat_box));
        split.set_position(270); split.set_resize_start_child(false); split.set_shrink_start_child(false);
        let sidebar_pane = sidebar.clone(); let split_pane = split.clone();
        sidebar_toggle.connect_toggled(move |toggle| {
            sidebar_pane.set_visible(toggle.is_active());
            if toggle.is_active() { split_pane.set_position(270); }
        });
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
                key_label.set_text(if profile_key(&entry.profile).is_some() { "key ready" } else { "key missing" });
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
                body.push_str(&format!("{}\n  transport: {}\n  state: {}\n  tools:\n", server.name, server.transport_name(), server.state()));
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
        profile_combo.connect_changed(move |combo| {
            if state_profile.borrow().profile_refreshing { return; }
            if let Some(index) = combo.active() { state_profile.borrow_mut().current = index as usize; refresh_profile(); save_settings(&state_profile); }
        });
        let state_provider = state.clone(); let combo_provider = profile_combo.clone();
        provider_button.connect_clicked(move |button| {
            let popover = gtk::Popover::new();
            popover.set_parent(button);
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let st = state_provider.borrow();
            for (index, entry) in st.profiles.iter().enumerate() {
                let item = gtk::Button::with_label(&entry.name);
                item.add_css_class("flat"); item.set_halign(gtk::Align::Start);
                if index == st.current { item.add_css_class("suggested-action"); }
                let combo = combo_provider.clone(); let pop = popover.clone();
                item.connect_clicked(move |_| { combo.set_active(Some(index as u32)); pop.popdown(); });
                menu.append(&item);
            }
            drop(st);
            popover.set_child(Some(&menu));
            popover.popup();
        });
        let state_search = state.clone(); let list_search = session_list.clone();
        search.connect_search_changed(move |entry| { state_search.borrow_mut().search = entry.text().to_string(); refresh_sessions(&state_search, &list_search); });
        let state_select_all = state.clone(); let list_select_all = session_list.clone();
        select_all.connect_clicked(move |_| {
            let all: Vec<String> = state_select_all.borrow().sessions.iter().map(|session| session.id.clone()).collect();
            let should_select = state_select_all.borrow().selected.len() != all.len();
            {
                let mut st = state_select_all.borrow_mut();
                st.selected.clear();
                if should_select { st.selected.extend(all); }
            }
            refresh_sessions(&state_select_all, &list_select_all);
        });

        let state_ws = state.clone(); let list_ws = session_list.clone(); let remove_ws_button = remove_workspace.clone();
        workspace_combo.connect_changed(move |combo| {
            if let Some(id) = combo.active_id() {
                let mut st = state_ws.borrow_mut();
                if id == ALL_WORKSPACES {
                    // Only the filter changes here: the working directory stays
                    // on the last concrete workspace so a new chat still has a
                    // sane cwd (and is tagged with it).
                    st.workspace_id = ALL_WORKSPACES.to_string();
                } else if let Some(workspace) = st.workspaces.iter().find(|item| item.id == id.as_str()).cloned() {
                    st.workspace_id = workspace.id; st.workspace = PathBuf::from(workspace.path);
                }
                let can_remove = st.workspace_id != ALL_WORKSPACES
                    && st.workspaces.iter().any(|item| item.id == st.workspace_id && !item.builtin);
                drop(st);
                remove_ws_button.set_sensitive(can_remove);
                refresh_sessions(&state_ws, &list_ws);
                save_settings(&state_ws);
            }
        });

        let state_add_ws = state.clone(); let window_add_ws = window.clone(); let combo_add_ws = workspace_combo.clone(); let status_add_ws = status.clone();
        add_workspace.connect_clicked(move |_| {
            let chooser = gtk::FileChooserNative::builder()
                .title("Add workspace folder")
                .transient_for(&window_add_ws)
                .action(gtk::FileChooserAction::SelectFolder)
                .build();
            let state = state_add_ws.clone(); let combo = combo_add_ws.clone(); let status = status_add_ws.clone(); let parent = window_add_ws.clone();
            chooser.connect_response(move |chooser, response| {
                if response != gtk::ResponseType::Accept { return; }
                let Some(path) = chooser.file().and_then(|file| file.path()) else { return; };
                // Selecting a folder that is already registered should select it,
                // not create a second empty copy.
                let existing = state.borrow().workspaces.iter()
                    .find(|item| Path::new(&item.path) == path).cloned();
                if let Some(workspace) = existing {
                    let mut st = state.borrow_mut();
                    st.workspace_id = workspace.id.clone();
                    st.workspace = PathBuf::from(&workspace.path);
                    drop(st);
                    combo.set_active_id(Some(&workspace.id));
                    status.set_text(&format!("workspace: {}", workspace.path));
                    save_settings(&state);
                    return;
                }
                let default = path.file_name().and_then(|name| name.to_str()).unwrap_or("workspace").to_string();
                let path_text = path.to_string_lossy().to_string();
                let state_name = state.clone(); let combo_name = combo.clone(); let status_name = status.clone();
                prompt_text(&parent, "Workspace name", &default, move |name| {
                    if name.trim().is_empty() { return; }
                    let (runtime, data, base) = { let st = state_name.borrow(); (st.runtime.clone(), st.data_dir.clone(), st.base.clone()) };
                    match runtime.block_on(workspaces::create(&data, &base, &name, &path_text)) {
                        Ok(workspace) => {
                            let mut st = state_name.borrow_mut();
                            st.workspaces.push(workspace.clone());
                            st.workspace_id = workspace.id.clone();
                            st.workspace = PathBuf::from(&workspace.path);
                            drop(st);
                            combo_name.append(Some(&workspace.id), &workspace.name);
                            combo_name.set_active_id(Some(&workspace.id));
                            status_name.set_text(&format!("workspace: {}", workspace.path));
                            save_settings(&state_name);
                        }
                        Err(error) => status_name.set_text(&format!("workspace failed: {error}")),
                    }
                });
            });
            chooser.show();
        });

        let state_remove = state.clone(); let window_remove = window.clone(); let combo_remove = workspace_combo.clone();
        let status_remove = status.clone(); let button_remove = remove_workspace.clone(); let list_remove = session_list.clone();
        remove_workspace.connect_clicked(move |_| {
            let (workspace, runtime, data, home) = {
                let st = state_remove.borrow();
                let workspace = st.workspaces.iter()
                    .find(|item| item.id == st.workspace_id && !item.builtin)
                    .cloned();
                (workspace, st.runtime.clone(), st.data_dir.clone(), st.home.clone())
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
            let state_response = state_remove.clone(); let combo_response = combo_remove.clone();
            let status_response = status_remove.clone(); let button_response = button_remove.clone();
            let list_response = list_remove.clone(); let ws_id = workspace.id.clone(); let ws_name = workspace.name.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "remove" { return; }
                let (runtime, data) = { let st = state_response.borrow(); (st.runtime.clone(), st.data_dir.clone()) };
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
                                    st.workspace_id = ALL_WORKSPACES.to_string();
                                    st.workspace = home.clone();
                                }
                            }
                            let can_remove = st.workspace_id != ALL_WORKSPACES
                                && st.workspaces.iter().any(|item| item.id == st.workspace_id && !item.builtin);
                            (st.workspace_id.clone(), can_remove)
                        };
                        // GtkComboBoxText removes by row index, not id.
                        combo_response.set_active_id(Some(&ws_id));
                        if let Some(index) = combo_response.active() {
                            combo_response.remove(index as i32);
                        }
                        combo_response.set_active_id(Some(&new_id));
                        button_response.set_sensitive(can_remove);
                        refresh_sessions(&state_response, &list_response);
                        save_settings(&state_response);
                        status_response.set_text(&format!("removed workspace: {ws_name}"));
                    }
                    Ok(false) => status_response.set_text("workspace not found"),
                    Err(error) => status_response.set_text(&format!("remove failed: {error}")),
                }
            });
            dialog.present();
        });

        let state_new = state.clone(); let title_new = chat_title.clone(); let status_new = status.clone(); let attachment_new = attachment_label.clone(); let chat_view_new = chat_view.clone();
        new_chat.connect_clicked(move |_| {
            { let mut st = state_new.borrow_mut(); st.session = None; clear_last_session(&st.data_dir); }
            chat_view_new.clear();
            state_new.borrow_mut().attachments.clear(); state_new.borrow_mut().images.clear(); attachment_new.set_text("");
            title_new.set_text("New chat"); status_new.set_text("ready");
        });

        let state_open = state.clone(); let chat_open = chat.clone(); let tools_open = tools.clone(); let title_open = chat_title.clone(); let list_open = session_list.clone();
        let window_open = window.clone(); let status_open = status.clone(); let chat_view_open = chat_view.clone(); let chat_scroll_open = chat_scroll.clone();
        let combo_open = workspace_combo.clone();
        session_list.connect_row_activated(move |_, row| {
            let id = row.widget_name().to_string();
            let (runtime, data, title, target_workspace) = {
                let mut st = state_open.borrow_mut();
                let found = st.sessions.iter().find(|item| item.id == id).cloned();
                // Opening a chat must select the workspace it is filed under,
                // so the picker, filter and cwd all agree. Legacy untagged
                // chats belong to Home.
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
                (st.runtime.clone(), st.data_dir.clone(), found.map(|item| item.title).unwrap_or_else(|| "Chat".into()), target_id)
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
                            chat_view_open.add_tool_output("Tool output", &content);
                            continue;
                        }
                        let role = if message.role == "assistant" { "Altair" } else if message.role == "user" { "You" } else { continue };
                        if role != last_role { chat_view_open.append_role(role); last_role = role; }
                        if role == "Altair" {
                            chat_view_open.append_markdown(&format!("{content}\n"));
                            if action_after[message_index] {
                                add_message_actions(&chat_open, &window_open, &id, message_index, &content, &state_open, &list_open, &status_open);
                            }
                        } else {
                            chat_view_open.append_user(&format!("{content}\n"));
                        }
                    }
                }
                state_open.borrow_mut().session = Some(id);
                save_last_session(&data, &state_open.borrow().session.clone().unwrap_or_default());
            }
            list_open.unselect_all();
            // The transcript was just rebuilt; wait for the layout to settle
            // before pinning to the bottom, otherwise the restored chat opens
            // part-way up.
            chat_view_open.scroll_to_bottom_settled();
        });

        let state_send = state.clone(); let chat_send = chat.clone(); let input_send = input.clone(); let status_send = status.clone();
        let send_button = send.clone(); let stop_send = stop.clone(); let tools_send = tools.clone(); let title_send = chat_title.clone();
        let list_send = session_list.clone();
        let window_send = window.clone(); let attachment_send = attachment_label.clone(); let chat_view_send = chat_view.clone();
        send.connect_clicked(move |_| {
            let prompt = { let buffer = input_send.buffer(); buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string() };
            if prompt.trim().is_empty() { return; }
            let mut st = state_send.borrow_mut();
            if st.busy { return; }
            if st.collapse_work == "next" { chat_view_send.collapse_work(); }
            let entry = &st.profiles[st.current.min(st.profiles.len() - 1)];
            let cancel = Arc::new(AtomicBool::new(false));
            let (tx, rx) = unbounded_channel();
            let approver = Arc::new(UiApprover(tx.clone()));
            let disabled_skills: Vec<String> = st.disabled_skills.iter().cloned().collect();
            let disabled_plugins: Vec<String> = st.disabled_plugins.iter().cloned().collect();
            let policy_override = st.policy_override;
            let reasoning_override = st.reasoning_override.clone();
            let config = match build_config(&st.workspace, &st.data_dir, &entry.profile, cancel.clone(), approver, st.mcp_servers.clone(), st.plugins.clone(), &disabled_skills, &disabled_plugins, policy_override, st.workspace_write, reasoning_override.as_deref()) {
                Ok(config) => config, Err(error) => { status_send.set_text(&format!("{error}")); return; }
            };
            let mut request = prompt.clone();
            for (name, content) in &st.attachments { request.push_str(&format!("\n\nAttached file: {name}\n```\n{content}\n```")); }
            let images: Vec<String> = st.images.iter().map(|(_, data)| data.clone()).collect();
            st.attachments.clear(); st.images.clear(); attachment_send.set_text("");
            if title_send.text() == "New chat" { title_send.set_text(&prompt.chars().take(50).collect::<String>()); }
            let session_id = st.session.clone();
            // Under "All workspaces" there is no id to tag, so the chat is
            // filed under the workspace it actually runs in.
            let workspace = active_workspace(&st);
            let data = st.data_dir.clone();
            st.busy = true; st.cancel = Some(cancel); status_send.set_text("sending…");
            // Sending is an explicit request to see the answer, so resume
            // following even if the user had scrolled up to read history.
            chat_view_send.resume_following();
            chat_view_send.append_role("You"); chat_view_send.append_user(&format!("{request}\n"));
            chat_view_send.append_role("Altair");
            let mark = chat_view_send.begin_assistant();
            st.response_start = Some(mark);
            input_send.buffer().set_text(""); send_button.set_sensitive(false); stop_send.set_sensitive(true);
            st.tx = tx.clone(); st.rx = Some(rx);
            let rt = st.runtime.clone();
            st.task = Some(rt.spawn(async move {
                let (session, history) = if let Some(id) = session_id {
                    match Session::open(&data, &id).await {
                        Ok(session) => match session.load_for_model().await { Ok(history) => (session, history), Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); return; } },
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
                save_last_session(&data, &session.id);
                let mut sink = Sink(tx.clone());
                match run_with_images(config, &session, &request, history, images, &mut sink).await {
                    Ok(_) => { let _ = tx.send(UiEvent::Done); }
                    Err(error) => { let _ = tx.send(UiEvent::Error(format!("{error:#}"))); }
                }
            }));
            drop(st);

            let state_poll = state_send.clone(); let chat_poll = chat_send.clone(); let tools_poll = tools_send.clone();
            let status_poll = status_send.clone(); let stop_poll = stop_send.clone(); let send_poll = send_button.clone();
            let list_poll = list_send.clone(); let window_poll = window_send.clone(); let chat_view_poll = chat_view_send.clone();
            gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
                let mut st = state_poll.borrow_mut();
                let mut events = Vec::new();
                if let Some(rx) = &mut st.rx { while let Ok(event) = rx.try_recv() { events.push(event); } }
                for event in events {
                    chat_view_poll.set_work_detail(st.work_detail);
                    match event {
                        UiEvent::Session(id) => st.session = Some(id),
                        UiEvent::Token(text) => chat_view_poll.append_text(&text),
                        UiEvent::Reasoning(text) => {
                            if let Some((_, label)) = &st.reasoning_row { let mut current = label.text().to_string(); current.push_str(&text); label.set_text(&current); }
                            else {
                                let (expander, label) = chat_view_poll.add_reasoning(&text);
                                st.reasoning_row = Some((expander, label));
                            }
                        }
                        UiEvent::ToolCall { name, arguments } => {
                            let card = chat_view_poll.add_tool(&name, &arguments);
                            st.tool_names.push(name.clone());
                            st.tool_rows.push(card);
                        }
                        UiEvent::ToolResult(result) => {
                            if let Some(card) = st.tool_rows.last() {
                                chat_view_poll.set_tool_result(card, &result);
                            }
                        }
                        UiEvent::Usage { prompt, completion, cached } => { st.last_usage = Some((prompt, completion, cached)); }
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
                                chat_view_poll.finish_assistant(&mark);
                                Some(content)
                            } else { None };
                            if let Some((expander, label)) = st.reasoning_row.take() { chat_view_poll.finish_reasoning(&expander, &label); }
                            if st.collapse_work == "completion" { chat_view_poll.collapse_work(); }
                            let session = st.session.clone();
                            let usage = st.last_usage.take();
                            st.busy = false; st.cancel = None; st.task = None; st.approval_session = false;
                            let status_text = match usage {
                                Some((prompt, completion, cached)) if cached > 0 => format!("ready · {prompt} in / {completion} out · {cached} cached"),
                                Some((prompt, completion, _)) => format!("ready · {prompt} in / {completion} out"),
                                None => "ready".to_string(),
                            };
                            status_poll.set_text(&status_text);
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
                            chat_view_poll.append_text(&format!("\nError: {error}\n")); stop_poll.set_sensitive(false); send_poll.set_sensitive(true);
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

        let palette_new = new_chat.clone(); let palette_settings = settings.clone(); let palette_mcp = mcp_button.clone(); let palette_tools = tools_button.clone();
        let palette_export = export_selected.clone(); let palette_input = input.clone(); let palette_window = window.clone();
        let palette_workspace = state.borrow().workspace.clone(); let palette_data = state.borrow().data_dir.clone(); let palette_runtime = state.borrow().runtime.clone();
        let palette_open = Rc::new(move || {
            let commands: Vec<(String, Box<dyn Fn()>)> = vec![
                ("New chat".into(), Box::new({ let button = palette_new.clone(); move || button.emit_clicked() })),
                ("Focus composer".into(), Box::new({ let input = palette_input.clone(); move || { input.grab_focus(); } })),
                ("Settings".into(), Box::new({ let button = palette_settings.clone(); move || button.emit_clicked() })),
                ("MCP servers".into(), Box::new({ let button = palette_mcp.clone(); move || button.emit_clicked() })),
                ("Recent tools".into(), Box::new({ let button = palette_tools.clone(); move || button.emit_clicked() })),
                ("Export selected chats".into(), Box::new({ let button = palette_export.clone(); move || button.emit_clicked() })),
                ("Files".into(), Box::new({ let window = palette_window.clone(); let root = palette_workspace.clone(); move || show_file_panel(&window, &root, "Files", false) })),
                ("Images".into(), Box::new({ let window = palette_window.clone(); let root = palette_workspace.clone(); move || show_file_panel(&window, &root, "Images", true) })),
                ("Tasks".into(), Box::new({ let window = palette_window.clone(); let runtime = palette_runtime.clone(); let data = palette_data.clone(); move || show_tasks_panel(&window, &runtime, &data) })),
            ];
            show_command_palette(&palette_window, commands);
        });
        let palette_key = palette_open.clone();
        let key = gtk::EventControllerKey::new();
        key.connect_key_pressed(move |_, key, _, state| {
            if state.contains(gtk::gdk::ModifierType::CONTROL_MASK) && key == gtk::gdk::Key::k {
                palette_key();
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        window.add_controller(key);

        {
            let st = state.borrow();
            apply_theme(st.theme, &st.home, st.custom_theme.as_deref());
        }
        let close_app = app.clone();
        window.connect_close_request(move |_| {
            close_app.quit();
            gtk::glib::Propagation::Proceed
        });
        window.present();
        let restore_state = state.clone();
        let restore_list = session_list.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            let (id, valid) = {
                let st = restore_state.borrow();
                match load_last_session(&st.data_dir) {
                    Some(id) => {
                        let valid = st.sessions.iter().any(|session| session.id == id);
                        (Some(id), valid)
                    }
                    None => (None, false),
                }
            };
            let Some(id) = id else { return; };
            if !valid {
                clear_last_session(&restore_state.borrow().data_dir);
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
    });
    app.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_engine::llm::Message;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "altair-gtk-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn summary(id: &str, workspace: &str, pinned: bool) -> SessionSummary {
        SessionSummary {
            id: id.into(),
            title: format!("chat {id}"),
            model: "m".into(),
            created_at: 0,
            updated_at: 0,
            pinned,
            message_count: 1,
            workspace: workspace.into(),
            workspace_name: workspace.into(),
        }
    }

    #[test]
    fn all_workspaces_shows_every_chat() {
        let chats = vec![
            summary("a", "home", false),
            summary("b", "ws-2", false),
            summary("c", "", false),
        ];
        for chat in &chats {
            assert!(
                chat_visible(chat, ALL_WORKSPACES, ""),
                "{} hidden under all",
                chat.id
            );
        }
    }

    #[test]
    fn pinned_chats_survive_a_workspace_filter() {
        let pinned = summary("p", "other-workspace", true);
        let plain = summary("q", "other-workspace", false);
        assert!(chat_visible(&pinned, "ws-1", ""));
        assert!(!chat_visible(&plain, "ws-1", ""));
    }

    #[test]
    fn untagged_chats_belong_to_home_and_search_still_narrows() {
        assert!(!chat_visible(&summary("legacy", "", false), "ws-1", ""));
        assert!(chat_visible(&summary("legacy", "", false), "home", ""));
        assert!(chat_visible(
            &summary("p", "ws-1", true),
            ALL_WORKSPACES,
            "chat p"
        ));
        assert!(!chat_visible(
            &summary("p", "ws-1", true),
            ALL_WORKSPACES,
            "no-such-chat"
        ));
    }

    fn profile(provider: &str, model: &str, env: &str) -> Profile {
        Profile {
            model: model.into(),
            endpoint: None,
            provider: Some(provider.into()),
            api_key_env: Some(env.into()),
            context_limit: None,
            max_tokens: None,
            temperature: None,
            think: None,
            reasoning_effort: None,
            max_depth: None,
            max_children: None,
            tool_policy: None,
            allow_tools: None,
            deny_tools: None,
        }
    }

    #[test]
    fn missing_key_reports_instead_of_sending() {
        let home = temp_dir("missing-key");
        std::fs::create_dir_all(home.join(".config/altair")).unwrap();
        // Pin the secrets file so the test cannot see the machine's real keys.
        let pinned = home.join("empty-secrets.env");
        std::fs::write(&pinned, "").unwrap();
        std::env::set_var("HARNESS_SECRETS", &pinned);
        let exported = std::env::var("DEEPSEEK_API_KEY").ok();
        std::env::remove_var("DEEPSEEK_API_KEY");
        let result = build_config(
            &home,
            &home.join("data"),
            &profile("deepseek", "deepseek-chat", "DEEPSEEK_API_KEY"),
            Arc::new(AtomicBool::new(false)),
            harness_engine::approval::deny(),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            &[],
            &[],
            None,
            false,
            None,
        );
        let error = match result {
            Ok(_) => panic!("missing key unexpectedly built a config"),
            Err(error) => error,
        };
        std::env::remove_var("HARNESS_SECRETS");
        if let Some(value) = exported {
            std::env::set_var("DEEPSEEK_API_KEY", value);
        }
        assert!(
            error.to_string().contains("missing DEEPSEEK_API_KEY"),
            "{error}"
        );
    }

    #[test]
    fn markdown_json_html_and_text_exports_contain_messages() {
        let data = temp_dir("exports");
        let runtime = Runtime::new().unwrap();
        let session = runtime
            .block_on(Session::create(&data, "deepseek-chat"))
            .unwrap();
        runtime
            .block_on(session.append(serde_json::json!({
                "type": "message",
                "message": Message::user("hello from qa"),
            })))
            .unwrap();
        runtime
            .block_on(session.append(serde_json::json!({
                "type": "message",
                "message": Message::assistant("world from qa".into(), Vec::new()),
            })))
            .unwrap();
        let md = format_session(&runtime, &data, &session.id, "md")
            .unwrap()
            .1;
        let json = format_session(&runtime, &data, &session.id, "json")
            .unwrap()
            .1;
        let html = format_session(&runtime, &data, &session.id, "html")
            .unwrap()
            .1;
        let txt = format_session(&runtime, &data, &session.id, "txt")
            .unwrap()
            .1;
        assert!(md.contains("## You") && md.contains("hello from qa"));
        assert!(json.contains("\"messages\"") && json.contains("world from qa"));
        assert!(html.contains("<pre>hello from qa</pre>"));
        assert!(txt.contains("You:\nhello from qa"));
    }
}
