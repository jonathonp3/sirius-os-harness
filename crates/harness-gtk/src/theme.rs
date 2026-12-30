//! Semantic built-in themes for the GTK harness apps.
//!
//! One color set drives libadwaita surfaces and the chat palette, so settings
//! cards, window chrome, and Markdown highlights stay consistent.

use std::cell::RefCell;

use gtk4::glib;
use sourceview5 as gsv;
use sourceview5::prelude::*;

use crate::view::ChatPalette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind { Light, Dark, GoldenSand }

impl ThemeKind {
    pub const ALL: [ThemeKind; 3] = [ThemeKind::Light, ThemeKind::Dark, ThemeKind::GoldenSand];

    pub fn spec(self) -> &'static ThemeSpec {
        match self { Self::Light => &LIGHT, Self::Dark => &DARK, Self::GoldenSand => &GOLDEN_SAND }
    }

    pub fn name(self) -> &'static str {
        match self { Self::Light => "Light", Self::Dark => "Dark", Self::GoldenSand => "Golden Sand" }
    }
}

pub struct ThemeSpec {
    pub dark: bool,
    pub window_bg: &'static str,
    pub window_fg: &'static str,
    pub view_bg: &'static str,
    pub view_fg: &'static str,
    pub headerbar_bg: &'static str,
    pub headerbar_fg: &'static str,
    pub sidebar_bg: &'static str,
    pub sidebar_fg: &'static str,
    pub card_bg: &'static str,
    pub card_fg: &'static str,
    pub popover_bg: &'static str,
    pub popover_fg: &'static str,
    pub dialog_bg: &'static str,
    pub dialog_fg: &'static str,
    pub accent_bg: &'static str,
    pub accent_fg: &'static str,
    pub accent_color: &'static str,
    pub border: &'static str,
    pub secondary_fg: &'static str,
    pub chat_user_fg: Option<&'static str>,
    pub chat_user_bg: &'static str,
    pub chat_agent_bg: &'static str,
    pub chat_inline_bg: &'static str,
    pub chat_inline_fg: &'static str,
    pub chat_code_bg: &'static str,
    pub chat_code_fg: &'static str,
    pub chat_heading_fg: &'static str,
    pub chat_bold_fg: &'static str,
    pub chat_link_fg: &'static str,
    pub chat_role_fg: &'static str,
}

pub static LIGHT: ThemeSpec = ThemeSpec {
    dark: false,
    window_bg: "#F5F7FA", window_fg: "#1F2328", view_bg: "#FFFFFF", view_fg: "#1F2328",
    headerbar_bg: "#EEF2F7", headerbar_fg: "#1F2328", sidebar_bg: "#EFF3F8", sidebar_fg: "#1F2328",
    card_bg: "#FFFFFF", card_fg: "#1F2328", popover_bg: "#FFFFFF", popover_fg: "#1F2328",
    dialog_bg: "#FFFFFF", dialog_fg: "#1F2328", accent_bg: "#0969DA", accent_fg: "#FFFFFF",
    accent_color: "#0969DA", border: "#C9D1D9", secondary_fg: "#57606A",
    chat_user_fg: Some("#2E7D32"), chat_user_bg: "#FFFFFF", chat_agent_bg: "#FFFFFF", chat_inline_bg: "#FFFFFF",
    chat_inline_fg: "#2563EB", chat_code_bg: "#EEF2F7", chat_code_fg: "#0B4F8A",
    chat_heading_fg: "#111827", chat_bold_fg: "#111827", chat_link_fg: "#0969DA", chat_role_fg: "#57606A",
};

pub static DARK: ThemeSpec = ThemeSpec {
    dark: true,
    window_bg: "#16181D", window_fg: "#E6E8EB", view_bg: "#1B1D22", view_fg: "#E6E8EB",
    headerbar_bg: "#101216", headerbar_fg: "#F0F2F5", sidebar_bg: "#1A1D22", sidebar_fg: "#E6E8EB",
    card_bg: "#20232A", card_fg: "#E6E8EB", popover_bg: "#20232A", popover_fg: "#E6E8EB",
    dialog_bg: "#1C1F24", dialog_fg: "#E6E8EB", accent_bg: "#1F6FEB", accent_fg: "#FFFFFF",
    accent_color: "#79C0FF", border: "#343841", secondary_fg: "#AAB2BD",
    chat_user_fg: Some("#7CCF8A"), chat_user_bg: "#1B1D22", chat_agent_bg: "#1B1D22", chat_inline_bg: "#1B1D22",
    chat_inline_fg: "#79C0FF", chat_code_bg: "#0F1115", chat_code_fg: "#9CDCFE",
    chat_heading_fg: "#FFFFFF", chat_bold_fg: "#FFFFFF", chat_link_fg: "#79C0FF", chat_role_fg: "#AAB2BD",
};

pub static GOLDEN_SAND: ThemeSpec = ThemeSpec {
    dark: false,
    // Legacy Golden Sand values, kept as the A/B baseline. The structural
    // token layer is new; these colors are the pre-token palette.
    window_bg: "#F8E7B7", window_fg: "#586E75", view_bg: "#FFFFFF", view_fg: "#586E75",
    headerbar_bg: "#F8E7B7", headerbar_fg: "#586E75", sidebar_bg: "#F8E7B7", sidebar_fg: "#586E75",
    card_bg: "#FFFFFF", card_fg: "#202020", popover_bg: "#FFFFFF", popover_fg: "#202020",
    dialog_bg: "#FFFFFF", dialog_fg: "#202020", accent_bg: "#3584E4", accent_fg: "#FFFFFF",
    accent_color: "#3584E4", border: "#93A1A1", secondary_fg: "#657B83",
    chat_user_fg: None, chat_user_bg: "#F6EFDC", chat_agent_bg: "#FFFFFF", chat_inline_bg: "#FEF7EB",
    chat_inline_fg: "#1F1F1F", chat_code_bg: "#FFFFFF", chat_code_fg: "#268BD2",
    chat_heading_fg: "#1F1F1F", chat_bold_fg: "#3A4A50", chat_link_fg: "#268BD2", chat_role_fg: "#657B83",
};

impl ThemeSpec {
    pub fn chat_palette(&self) -> ChatPalette {
        ChatPalette {
            role_fg: self.chat_role_fg.into(), user_fg: self.chat_user_fg.map(str::to_string), user_bg: self.chat_user_bg.into(), agent_bg: self.chat_agent_bg.into(),
            heading_fg: self.chat_heading_fg.into(), bold_fg: self.chat_bold_fg.into(), code_fg: self.chat_code_fg.into(),
            code_bg: self.chat_code_bg.into(), inline_fg: self.chat_inline_fg.into(),
            inline_bg: self.chat_inline_bg.into(), link_fg: self.chat_link_fg.into(),
        }
    }

    pub fn css(&self) -> String {
        let shade = if self.dark { "rgba(0, 0, 0, 0.30)" } else { "rgba(0, 0, 0, 0.08)" };
        let colors = [
            ("window_bg_color", self.window_bg), ("window_fg_color", self.window_fg),
            ("view_bg_color", self.view_bg), ("view_fg_color", self.view_fg),
            ("headerbar_bg_color", self.headerbar_bg), ("headerbar_fg_color", self.headerbar_fg),
            ("headerbar_border_color", self.border), ("headerbar_backdrop_color", self.headerbar_bg),
            ("headerbar_shade_color", shade), ("sidebar_bg_color", self.sidebar_bg),
            ("sidebar_fg_color", self.sidebar_fg), ("sidebar_backdrop_color", self.sidebar_bg),
            ("sidebar_shade_color", shade), ("sidebar_border_color", self.border),
            ("secondary_sidebar_bg_color", self.sidebar_bg), ("secondary_sidebar_fg_color", self.sidebar_fg),
            ("card_bg_color", self.card_bg), ("card_fg_color", self.card_fg), ("card_shade_color", shade),
            ("popover_bg_color", self.popover_bg), ("popover_fg_color", self.popover_fg), ("popover_shade_color", shade),
            ("dialog_bg_color", self.dialog_bg), ("dialog_fg_color", self.dialog_fg),
            ("secondary_bg_color", self.sidebar_bg), ("secondary_fg_color", self.secondary_fg),
            ("accent_bg_color", self.accent_bg), ("accent_fg_color", self.accent_fg), ("accent_color", self.accent_color),
            ("borders", self.border), ("unfocused_borders", self.border), ("shade_color", shade),
            ("theme_bg_color", self.window_bg), ("theme_fg_color", self.window_fg),
            ("theme_base_color", self.view_bg), ("theme_text_color", self.view_fg),
            ("theme_selected_bg_color", self.accent_bg), ("theme_selected_fg_color", self.accent_fg),
        ];
        let mut css = String::new();
        for (name, value) in colors { css.push_str(&format!("@define-color {name} {value};\n")); }
        css.push_str(
            "window, .background { background-color: @window_bg_color; color: @window_fg_color; }\n\
             headerbar { background-color: @headerbar_bg_color; color: @headerbar_fg_color; }\n\
             window.settings-window, .settings-page { background-color: @window_bg_color; color: @window_fg_color; }\n\
             .chat-transcript, .chat-transcript text { background-color: @view_bg_color; color: @view_fg_color; }\n\
             entry, spinbutton { background-color: @view_bg_color; color: @view_fg_color; border-color: @borders; }\n",
        );
        css
    }
}

pub const WIDGET_CSS: &str = "\
frame.model-active { border: 2px solid @accent_bg_color; border-radius: 10px; background-color: alpha(@accent_bg_color, 0.12); }\n\
label.active-badge { background-color: @accent_bg_color; color: @accent_fg_color; border-radius: 6px; padding: 2px 6px; }\n\
expander.tool-card, frame.file-card { background-color: alpha(@window_fg_color, 0.06); border: 1px solid alpha(@window_fg_color, 0.15); border-radius: 8px; }\n\
expander.analysis-complete { border-bottom: 1px solid alpha(@window_fg_color, 0.15); }\n";

const HARNESS_DARK_XML: &str = include_str!("../styles/harness-dark.xml");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerScheme {
    Default,
    Light,
    Dark,
}

thread_local! {
    static COMPOSER_BUFFERS: RefCell<Vec<gsv::Buffer>> = const { RefCell::new(Vec::new()) };
}

/// Register a composer buffer so its GtkSourceView colors follow the app theme.
pub fn register_composer(buffer: &gsv::Buffer) {
    COMPOSER_BUFFERS.with(|buffers| buffers.borrow_mut().push(buffer.clone()));
}

fn composer_scheme(mode: ComposerScheme) -> Option<gsv::StyleScheme> {
    match mode {
        ComposerScheme::Default => None,
        ComposerScheme::Light => gsv::StyleSchemeManager::new().scheme("Adwaita"),
        ComposerScheme::Dark => {
            let manager = gsv::StyleSchemeManager::new();
            let cache_dir = glib::user_cache_dir().join("sirius-harness/styles");
            if std::fs::create_dir_all(&cache_dir).is_ok() {
                let path = cache_dir.join("harness-dark.xml");
                if std::fs::read_to_string(&path).ok().as_deref() != Some(HARNESS_DARK_XML) {
                    let _ = std::fs::write(&path, HARNESS_DARK_XML);
                }
                manager.prepend_search_path(&cache_dir.to_string_lossy());
                manager.force_rescan();
                if let Some(scheme) = manager.scheme("harness-dark") {
                    return Some(scheme);
                }
            }
            manager.scheme("Adwaita-dark")
        }
    }
}

/// Apply the selected GtkSourceView scheme to every registered composer buffer.
pub fn apply_composer_scheme(mode: ComposerScheme) {
    let scheme = composer_scheme(mode);
    COMPOSER_BUFFERS.with(|buffers| {
        for buffer in buffers.borrow().iter() {
            buffer.set_style_scheme(scheme.as_ref());
        }
    });
}

fn luminance(hex: &str) -> f64 {
    let hex = hex.trim_start_matches('#');
    let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).expect("valid hex") as f64 / 255.0;
    let linear = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(channel(0)) + 0.7152 * linear(channel(2)) + 0.0722 * linear(channel(4))
}

pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let (lighter, darker) = { let (a, b) = (luminance(a), luminance(b)); if a >= b { (a, b) } else { (b, a) } };
    (lighter + 0.05) / (darker + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(label: &str, fg: &str, bg: &str, minimum: f64) {
        let ratio = contrast_ratio(fg, bg);
        assert!(ratio >= minimum, "{label}: {fg} on {bg} is {ratio:.2}:1, expected {minimum}:1");
    }

    #[test]
    fn focus_themes_meet_readability_targets() {
        for kind in [ThemeKind::Light, ThemeKind::Dark] {
            let t = kind.spec();
            let n = kind.name();
            check(&format!("{n} window"), t.window_fg, t.window_bg, 7.0);
            check(&format!("{n} view"), t.view_fg, t.view_bg, 7.0);
            check(&format!("{n} card"), t.card_fg, t.card_bg, 7.0);
            check(&format!("{n} header"), t.headerbar_fg, t.headerbar_bg, 7.0);
            check(&format!("{n} accent"), t.accent_fg, t.accent_bg, 4.5);
            check(&format!("{n} accent text"), t.accent_color, t.window_bg, 4.5);
            check(&format!("{n} secondary text"), t.secondary_fg, t.window_bg, 4.5);
            check(&format!("{n} heading"), t.chat_heading_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} bold"), t.chat_bold_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} link"), t.chat_link_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} role"), t.chat_role_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} code"), t.chat_code_fg, t.chat_code_bg, 4.5);
            check(&format!("{n} inline"), t.chat_inline_fg, t.chat_inline_bg, 4.5);
            check(&format!("{n} user text"), t.chat_user_fg.expect("user foreground"), t.chat_agent_bg, 4.5);
            check(&format!("{n} code block"), t.chat_code_bg, t.chat_agent_bg, 1.08);
            check(&format!("{n} card surface"), t.card_bg, t.window_bg, 1.05);
            assert_eq!(t.chat_user_bg, t.chat_agent_bg, "{n} prompt should have no shade");
            assert_eq!(t.chat_inline_bg, t.chat_agent_bg, "{n} inline code should have no shade");
        }
    }

    #[test]
    fn golden_sand_preserves_the_legacy_palette() {
        let t = ThemeKind::GoldenSand.spec();
        assert_eq!(t.window_bg, "#F8E7B7");
        assert_eq!(t.window_fg, "#586E75");
        assert_eq!(t.card_bg, "#FFFFFF");
        assert_eq!(t.accent_bg, "#3584E4");
        assert_eq!(t.chat_user_bg, "#F6EFDC");
        assert!(t.chat_user_fg.is_none());
        assert_eq!(t.chat_inline_bg, "#FEF7EB");
        assert_eq!(t.chat_code_bg, "#FFFFFF");
        assert_eq!(t.chat_code_fg, "#268BD2");
        assert_eq!(t.chat_link_fg, "#268BD2");
        assert_eq!(t.chat_heading_fg, "#1F1F1F");
        assert_eq!(t.chat_bold_fg, "#3A4A50");
        assert_eq!(t.chat_role_fg, "#657B83");
    }

    #[test]
    fn dark_composer_scheme_contains_required_styles() {
        assert!(HARNESS_DARK_XML.contains("id=\"harness-dark\""));
        for style in ["text", "selection", "def:comment", "def:keyword", "def:string", "def:inline-code", "def:preformatted-section"] {
            assert!(HARNESS_DARK_XML.contains(&format!("name=\"{style}\"")), "missing {style}");
        }
    }
}
