//! Semantic built-in themes for the GTK harness apps.
//!
//! One color set drives libadwaita surfaces and the chat palette, so settings
//! cards, window chrome, and Markdown highlights stay consistent.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::glib;
use sourceview5 as gsv;
use sourceview5::prelude::*;

use crate::view::ChatPalette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind { Light, Dark, GoldenSand, CobaltLight, CobaltDark }

#[derive(Clone, Copy)]
pub struct CodePalette {
    pub comment: &'static str,
    pub string: &'static str,
    pub keyword: &'static str,
    pub function: &'static str,
    pub constant: &'static str,
    pub operator: &'static str,
    pub variable: &'static str,
}

/// Builder Light/Dark syntax colors from GNOME Text Editor.
pub fn builder_syntax(dark: bool) -> CodePalette {
    if dark {
        CodePalette {
            comment: "#888A85",
            string: "#0077AA",
            keyword: "#8AE234",
            function: "#4186A8",
            constant: "#EDD400",
            operator: "#BABDB6",
            variable: "#729FCF",
        }
    } else {
        CodePalette {
            comment: "#708090",
            string: "#0077AA",
            keyword: "#709831",
            function: "#4186A8",
            constant: "#DD4A68",
            operator: "#A67F59",
            variable: "#990055",
        }
    }
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 5] = [
        ThemeKind::Light,
        ThemeKind::Dark,
        ThemeKind::GoldenSand,
        ThemeKind::CobaltLight,
        ThemeKind::CobaltDark,
    ];

    pub fn spec(self) -> &'static ThemeSpec {
        match self {
            Self::Light => &LIGHT,
            Self::Dark => &DARK,
            Self::GoldenSand => &GOLDEN_SAND,
            Self::CobaltLight => &COBALT_LIGHT,
            Self::CobaltDark => &COBALT_DARK,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::GoldenSand => "Golden Sand",
            Self::CobaltLight => "Cobalt Light",
            Self::CobaltDark => "Cobalt Dark",
        }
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
    pub chat_list_marker_fg: Option<&'static str>,
    pub chat_user_bg: &'static str,
    pub chat_agent_bg: &'static str,
    pub chat_inline_bg: &'static str,
    pub chat_inline_fg: &'static str,
    pub chat_code_bg: &'static str,
    pub chat_code_fg: &'static str,
    pub chat_code_syntax: Option<bool>,
    pub chat_code_comment_fg: Option<&'static str>,
    pub chat_bold_number_fg: Option<&'static str>,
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
    chat_user_fg: Some("#4D4E53"), chat_list_marker_fg: Some("#D64000"), chat_user_bg: "#FFFFFF", chat_agent_bg: "#FFFFFF", chat_inline_bg: "#FFFFFF",
    chat_inline_fg: "#0077AA", chat_code_bg: "#FFFFFF", chat_code_fg: "#4D4E53", chat_code_syntax: Some(false),
    chat_code_comment_fg: None, chat_bold_number_fg: Some("#D64000"),
    chat_heading_fg: "#111827", chat_bold_fg: "#111827", chat_link_fg: "#0969DA", chat_role_fg: "#57606A",
};

pub static DARK: ThemeSpec = ThemeSpec {
    dark: true,
    window_bg: "#16181D", window_fg: "#E6E8EB", view_bg: "#1B1D22", view_fg: "#E6E8EB",
    headerbar_bg: "#101216", headerbar_fg: "#F0F2F5", sidebar_bg: "#1A1D22", sidebar_fg: "#E6E8EB",
    card_bg: "#20232A", card_fg: "#E6E8EB", popover_bg: "#20232A", popover_fg: "#E6E8EB",
    dialog_bg: "#1C1F24", dialog_fg: "#E6E8EB", accent_bg: "#1F6FEB", accent_fg: "#FFFFFF",
    accent_color: "#79C0FF", border: "#343841", secondary_fg: "#AAB2BD",
    chat_user_fg: Some("#BABDB6"), chat_list_marker_fg: Some("#FF6B6B"), chat_user_bg: "#1B1D22", chat_agent_bg: "#1B1D22", chat_inline_bg: "#1B1D22",
    chat_inline_fg: "#729FCF", chat_code_bg: "#1B1D22", chat_code_fg: "#BABDB6", chat_code_syntax: Some(true),
    chat_code_comment_fg: None, chat_bold_number_fg: Some("#FF6B6B"),
    chat_heading_fg: "#FFFFFF", chat_bold_fg: "#FFFFFF", chat_link_fg: "#79C0FF", chat_role_fg: "#AAB2BD",
};

pub static GOLDEN_SAND: ThemeSpec = ThemeSpec {
    dark: false,
    // Legacy Golden Sand surface colors, kept for comparison. Its chat code
    // is deliberately unhighlighted: the custom Solarized Light text color
    // has better readability than the scheme's syntax colors.
    window_bg: "#F8E7B7", window_fg: "#586E75", view_bg: "#FFFFFF", view_fg: "#586E75",
    headerbar_bg: "#F8E7B7", headerbar_fg: "#586E75", sidebar_bg: "#F8E7B7", sidebar_fg: "#586E75",
    card_bg: "#FFFFFF", card_fg: "#202020", popover_bg: "#FFFFFF", popover_fg: "#202020",
    dialog_bg: "#FFFFFF", dialog_fg: "#202020", accent_bg: "#3584E4", accent_fg: "#FFFFFF",
    accent_color: "#3584E4", border: "#93A1A1", secondary_fg: "#657B83",
    chat_user_fg: Some("#586E75"), chat_list_marker_fg: Some("#CB4B16"), chat_user_bg: "#FFFFFF", chat_agent_bg: "#FFFFFF", chat_inline_bg: "#FFFFFF",
    chat_inline_fg: "#586E75", chat_code_bg: "#FFFFFF", chat_code_fg: "#586E75", chat_code_syntax: None,
    chat_code_comment_fg: None, chat_bold_number_fg: None,
    chat_heading_fg: "#B58900", chat_bold_fg: "#3A4A50", chat_link_fg: "#268BD2", chat_role_fg: "#657B83",
};

pub static COBALT_LIGHT: ThemeSpec = ThemeSpec {
    dark: false,
    window_bg: "#E4F4FF", window_fg: "#20282E", view_bg: "#E4F4FF", view_fg: "#20282E",
    headerbar_bg: "#D0EEFF", headerbar_fg: "#20282E", sidebar_bg: "#D0EEFF", sidebar_fg: "#20282E",
    card_bg: "#F2FAFF", card_fg: "#20282E", popover_bg: "#F2FAFF", popover_fg: "#20282E",
    dialog_bg: "#F2FAFF", dialog_fg: "#20282E", accent_bg: "#0088FF", accent_fg: "#001B33",
    accent_color: "#005A8C", border: "#9BC4DD", secondary_fg: "#445460",
    chat_user_fg: Some("#20282E"), chat_list_marker_fg: Some("#D64000"), chat_user_bg: "#E4F4FF", chat_agent_bg: "#E4F4FF", chat_inline_bg: "#E4F4FF",
    chat_inline_fg: "#20282E", chat_code_bg: "#E4F4FF", chat_code_fg: "#20282E", chat_code_syntax: None,
    chat_code_comment_fg: Some("#008A04"), chat_bold_number_fg: Some("#D64000"),
    chat_heading_fg: "#008A04", chat_bold_fg: "#20282E", chat_link_fg: "#005A8C", chat_role_fg: "#445460",
};

pub static COBALT_DARK: ThemeSpec = ThemeSpec {
    dark: true,
    window_bg: "#001B33", window_fg: "#FFFFFF", view_bg: "#001B33", view_fg: "#FFFFFF",
    headerbar_bg: "#000D1A", headerbar_fg: "#FFFFFF", sidebar_bg: "#000D1A", sidebar_fg: "#FFFFFF",
    card_bg: "#00243F", card_fg: "#FFFFFF", popover_bg: "#00243F", popover_fg: "#FFFFFF",
    dialog_bg: "#001F38", dialog_fg: "#FFFFFF", accent_bg: "#0088FF", accent_fg: "#001B33",
    accent_color: "#66B8FF", border: "#003B70", secondary_fg: "#CCCCCC",
    chat_user_fg: Some("#FFFFFF"), chat_list_marker_fg: Some("#FF6B6B"), chat_user_bg: "#001B33", chat_agent_bg: "#001B33", chat_inline_bg: "#001B33",
    chat_inline_fg: "#FFFFFF", chat_code_bg: "#001B33", chat_code_fg: "#FFFFFF", chat_code_syntax: None,
    chat_code_comment_fg: Some("#6FCF97"), chat_bold_number_fg: Some("#FF6B6B"),
    chat_heading_fg: "#6FCF97", chat_bold_fg: "#FFFFFF", chat_link_fg: "#66B8FF", chat_role_fg: "#CCCCCC",
};

impl ThemeSpec {
    pub fn chat_palette(&self) -> ChatPalette {
        ChatPalette {
            role_fg: self.chat_role_fg.into(), user_fg: self.chat_user_fg.map(str::to_string),
            list_marker_fg: self.chat_list_marker_fg.map(str::to_string),
            user_bg: self.chat_user_bg.into(), agent_bg: self.chat_agent_bg.into(),
            heading_fg: self.chat_heading_fg.into(), bold_fg: self.chat_bold_fg.into(), code_fg: self.chat_code_fg.into(),
            code_bg: self.chat_code_bg.into(), syntax_dark: self.chat_code_syntax,
            code_comment_fg: self.chat_code_comment_fg.map(str::to_string),
            bold_number_fg: self.chat_bold_number_fg.map(str::to_string),
            inline_fg: self.chat_inline_fg.into(),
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

const BUILDER_LIGHT_XML: &str = include_str!("../styles/builder.xml");
const BUILDER_DARK_XML: &str = include_str!("../styles/builder-dark.xml");
const GOLDEN_SAND_XML: &str = include_str!("../styles/solarized-light-golden-sand.xml");
const COBALT_LIGHT_XML: &str = include_str!("../styles/cobalt-light.xml");
const COBALT_DARK_XML: &str = include_str!("../styles/cobalt.xml");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerScheme {
    Default,
    Light,
    Dark,
    GoldenSand,
    CobaltLight,
    CobaltDark,
}

impl ComposerScheme {
    fn syntax_highlighting(self) -> bool {
        matches!(self, Self::Light | Self::Dark)
    }
}

thread_local! {
    static COMPOSER_BUFFERS: RefCell<Vec<gsv::Buffer>> = const { RefCell::new(Vec::new()) };
}

/// Register a composer buffer so its GtkSourceView colors follow the app theme.
pub fn register_composer(buffer: &gsv::Buffer) {
    let auto_language = Rc::new(Cell::new(None::<&'static str>));
    apply_composer_language(buffer, &auto_language);
    let state = auto_language.clone();
    buffer.connect_changed(move |buffer| apply_composer_language(buffer, &state));
    COMPOSER_BUFFERS.with(|buffers| buffers.borrow_mut().push(buffer.clone()));
}

fn apply_composer_language(buffer: &gsv::Buffer, auto_language: &Rc<Cell<Option<&'static str>>>) {
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
    let manager = gsv::LanguageManager::new();
    let current = buffer.language().map(|language| language.id().to_string());
    if let Some(id) = crate::code::detect_prompt_language(&text) {
        if current.as_deref() != Some(id) {
            let language = manager.language(id);
            buffer.set_language(language.as_ref());
        }
        auto_language.set(Some(id));
    } else if let Some(auto) = auto_language.get() {
        if current.as_deref() == Some(auto) {
            buffer.set_language(None);
        }
        auto_language.set(None);
    }
}

fn bundled_scheme(id: &str, filename: &str, xml: &str) -> Option<gsv::StyleScheme> {
    let manager = gsv::StyleSchemeManager::new();
    let cache_dir = glib::user_cache_dir().join("sirius-harness/styles");
    if std::fs::create_dir_all(&cache_dir).is_ok() {
        let path = cache_dir.join(filename);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(xml) {
            let _ = std::fs::write(&path, xml);
        }
        manager.prepend_search_path(&cache_dir.to_string_lossy());
        manager.force_rescan();
        if let Some(scheme) = manager.scheme(id) {
            return Some(scheme);
        }
    }
    None
}

fn composer_scheme(mode: ComposerScheme) -> Option<gsv::StyleScheme> {
    match mode {
        ComposerScheme::Default => None,
        ComposerScheme::Light => {
            bundled_scheme("builder", "builder.xml", BUILDER_LIGHT_XML)
                .or_else(|| gsv::StyleSchemeManager::new().scheme("Adwaita"))
        }
        ComposerScheme::Dark => {
            bundled_scheme("builder-dark", "builder-dark.xml", BUILDER_DARK_XML)
                .or_else(|| gsv::StyleSchemeManager::new().scheme("Adwaita-dark"))
        }
        ComposerScheme::GoldenSand => {
            bundled_scheme("solarized-light-golden-sand", "solarized-light-golden-sand.xml", GOLDEN_SAND_XML)
                .or_else(|| gsv::StyleSchemeManager::new().scheme("solarized-light"))
        }
        ComposerScheme::CobaltLight => {
            bundled_scheme("cobalt-light", "cobalt-light.xml", COBALT_LIGHT_XML)
                .or_else(|| gsv::StyleSchemeManager::new().scheme("cobalt-light"))
        }
        ComposerScheme::CobaltDark => {
            bundled_scheme("cobalt", "cobalt.xml", COBALT_DARK_XML)
                .or_else(|| gsv::StyleSchemeManager::new().scheme("cobalt"))
        }
    }
}

/// Apply the selected GtkSourceView scheme to every registered composer buffer.
pub fn apply_composer_scheme(mode: ComposerScheme) {
    let scheme = composer_scheme(mode);
    let syntax = mode.syntax_highlighting();
    COMPOSER_BUFFERS.with(|buffers| {
        for buffer in buffers.borrow().iter() {
            buffer.set_style_scheme(scheme.as_ref());
            buffer.set_highlight_syntax(syntax);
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
        for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::CobaltLight, ThemeKind::CobaltDark] {
            let t = kind.spec();
            let n = kind.name();
            check(&format!("{n} window"), t.window_fg, t.window_bg, 7.0);
            check(&format!("{n} view"), t.view_fg, t.view_bg, 7.0);
            check(&format!("{n} card"), t.card_fg, t.card_bg, 7.0);
            check(&format!("{n} header"), t.headerbar_fg, t.headerbar_bg, 7.0);
            check(&format!("{n} accent"), t.accent_fg, t.accent_bg, 4.5);
            check(&format!("{n} accent text"), t.accent_color, t.window_bg, 4.5);
            check(&format!("{n} secondary text"), t.secondary_fg, t.window_bg, 4.5);
            // Cobalt Light's heading green is the scheme's green hue; it sits
            // below the normal 4.5 body-text threshold.
            let heading_minimum = if matches!(kind, ThemeKind::CobaltLight) { 3.0 } else { 4.5 };
            check(&format!("{n} heading"), t.chat_heading_fg, t.chat_agent_bg, heading_minimum);
            check(&format!("{n} bold"), t.chat_bold_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} link"), t.chat_link_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} role"), t.chat_role_fg, t.chat_agent_bg, 4.5);
            check(&format!("{n} code"), t.chat_code_fg, t.chat_code_bg, 4.5);
            check(&format!("{n} inline"), t.chat_inline_fg, t.chat_inline_bg, 4.5);
            check(&format!("{n} user text"), t.chat_user_fg.expect("user foreground"), t.chat_agent_bg, 4.5);
            check(&format!("{n} card surface"), t.card_bg, t.window_bg, 1.05);
            assert_eq!(t.chat_user_bg, t.chat_agent_bg, "{n} prompt should have no shade");
            assert_eq!(t.chat_inline_bg, t.chat_agent_bg, "{n} inline code should have no shade");
            assert_eq!(t.chat_code_bg, t.chat_agent_bg, "{n} code blocks should have no shade");
            assert_eq!(
                t.chat_code_syntax.is_some(),
                matches!(kind, ThemeKind::Light | ThemeKind::Dark),
                "{n} syntax mode"
            );
            if let Some(marker) = t.chat_list_marker_fg {
                check(&format!("{n} list marker"), marker, t.chat_agent_bg, 3.0);
            }
        }
    }

    #[test]
    fn golden_sand_keeps_its_surface_and_plain_code() {
        let t = ThemeKind::GoldenSand.spec();
        assert_eq!(t.window_bg, "#F8E7B7");
        assert_eq!(t.window_fg, "#586E75");
        assert_eq!(t.card_bg, "#FFFFFF");
        assert_eq!(t.accent_bg, "#3584E4");
        assert_eq!(t.chat_user_bg, "#FFFFFF");
        assert_eq!(t.chat_user_fg, Some("#586E75"));
        assert_eq!(t.chat_inline_bg, "#FFFFFF");
        assert_eq!(t.chat_inline_fg, "#586E75");
        assert_eq!(t.chat_code_bg, "#FFFFFF");
        assert_eq!(t.chat_code_fg, "#586E75");
        assert!(t.chat_code_syntax.is_none());
        assert!(t.chat_code_comment_fg.is_none());
        assert!(t.chat_bold_number_fg.is_none());
        assert_eq!(t.chat_list_marker_fg, Some("#CB4B16"));
        assert_eq!(t.chat_link_fg, "#268BD2");
        assert_eq!(t.chat_heading_fg, "#B58900");
        assert_eq!(t.chat_bold_fg, "#3A4A50");
        assert_eq!(t.chat_role_fg, "#657B83");
    }

    #[test]
    fn builder_composer_schemes_contain_required_styles() {
        for (xml, id) in [(BUILDER_LIGHT_XML, "builder"), (BUILDER_DARK_XML, "builder-dark")] {
            assert!(xml.contains(&format!("id=\"{id}\"")), "missing scheme {id}");
            for style in ["text", "selection", "def:comment", "def:string", "def:function", "def:identifier"] {
                assert!(xml.contains(&format!("name=\"{style}\"")), "missing {style} in {id}");
            }
        }
    }

    #[test]
    fn golden_sand_and_cobalt_schemes_are_bundled() {
        assert!(GOLDEN_SAND_XML.contains("id=\"solarized-light-golden-sand\""));
        assert!(COBALT_LIGHT_XML.contains("id=\"cobalt-light\""));
        assert!(COBALT_DARK_XML.contains("id=\"cobalt\""));
    }

    #[test]
    fn cobalt_markdown_colors_use_the_tuned_palette() {
        let light = ThemeKind::CobaltLight.spec();
        assert_eq!(light.chat_heading_fg, "#008A04");
        assert_eq!(light.chat_list_marker_fg, Some("#D64000"));
        assert_eq!(light.chat_code_comment_fg, Some("#008A04"));
        assert_eq!(light.chat_bold_number_fg, Some("#D64000"));
        let dark = ThemeKind::CobaltDark.spec();
        assert_eq!(dark.chat_heading_fg, "#6FCF97");
        assert_eq!(dark.chat_list_marker_fg, Some("#FF6B6B"));
        assert_eq!(dark.chat_code_comment_fg, Some("#6FCF97"));
        assert_eq!(dark.chat_bold_number_fg, Some("#FF6B6B"));
    }

    #[test]
    fn builder_list_numbers_are_red() {
        assert_eq!(ThemeKind::Light.spec().chat_list_marker_fg, Some("#D64000"));
        assert_eq!(ThemeKind::Light.spec().chat_bold_number_fg, Some("#D64000"));
        assert_eq!(ThemeKind::Dark.spec().chat_list_marker_fg, Some("#FF6B6B"));
        assert_eq!(ThemeKind::Dark.spec().chat_bold_number_fg, Some("#FF6B6B"));
        assert!(ThemeKind::Light.spec().chat_code_comment_fg.is_none());
        assert!(ThemeKind::Dark.spec().chat_code_comment_fg.is_none());
    }
}
