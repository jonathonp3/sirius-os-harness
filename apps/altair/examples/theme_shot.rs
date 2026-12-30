use std::rc::Rc;

use gtk4 as gtk;
use gtk::prelude::*;
use harness_gtk::theme::ThemeKind;
use harness_gtk::view::{ChatPalette, ChatView, MessageActions};
use libadwaita as adw;

fn palette(name: &str) -> ChatPalette {
    match name {
        "light" => ThemeKind::Light.spec().chat_palette(),
        "dark" => ThemeKind::Dark.spec().chat_palette(),
        "golden" => ThemeKind::GoldenSand.spec().chat_palette(),
        "cobalt-light" => ThemeKind::CobaltLight.spec().chat_palette(),
        "cobalt-dark" => ThemeKind::CobaltDark.spec().chat_palette(),
        "sepia" => ChatPalette { role_fg: "#6b5a45".into(), user_fg: None, list_marker_fg: None, user_bg: "#EFE2C8".into(), agent_bg: "#FFFAF0".into(), heading_fg: "#3b2f2f".into(), bold_fg: "#3b2f2f".into(), code_fg: "#8A5A00".into(), code_bg: "#FFFAF0".into(), syntax_dark: None, code_comment_fg: None, bold_number_fg: None, inline_fg: "#3b2f2f".into(), inline_bg: "#F3DFB7".into(), link_fg: "#8A5A00".into() },
        "xterm" => ChatPalette { role_fg: "#B0B0B0".into(), user_fg: None, list_marker_fg: None, user_bg: "#1A1A1A".into(), agent_bg: "#000000".into(), heading_fg: "#FFFF00".into(), bold_fg: "#FFFF00".into(), code_fg: "#00FFFF".into(), code_bg: "#050505".into(), syntax_dark: None, code_comment_fg: None, bold_number_fg: None, inline_fg: "#FFFF00".into(), inline_bg: "#333300".into(), link_fg: "#5C5CFF".into() },
        _ => ChatPalette::default(),
    }
}

fn main() -> anyhow::Result<()> {
    gtk::init()?;
    adw::init()?;
    let name = std::env::args().nth(1).unwrap_or_else(|| "light".into());
    let dark = matches!(name.as_str(), "dark" | "xterm");
    adw::StyleManager::default().set_color_scheme(if dark { adw::ColorScheme::ForceDark } else { adw::ColorScheme::ForceLight });
    let out = std::env::args().nth(2).unwrap_or_else(|| format!("theme-{name}.png"));
    let view = ChatView::new_with_palette(palette(&name));
    view.text.set_widget_name("theme-check");
    let (bg, fg) = match name.as_str() {
        "light" => (ThemeKind::Light.spec().view_bg, ThemeKind::Light.spec().view_fg),
        "dark" => (ThemeKind::Dark.spec().view_bg, ThemeKind::Dark.spec().view_fg),
        "xterm" => ("#000000", "#F5F5F5"),
        "sepia" => ("#f4ecd8", "#3b2f2f"),
        "golden" => (ThemeKind::GoldenSand.spec().view_bg, ThemeKind::GoldenSand.spec().view_fg),
        "cobalt-light" => (ThemeKind::CobaltLight.spec().view_bg, ThemeKind::CobaltLight.spec().view_fg),
        "cobalt-dark" => (ThemeKind::CobaltDark.spec().view_bg, ThemeKind::CobaltDark.spec().view_fg),
        _ => ("#FFFFFF", "#1f1f1f"),
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_data(&format!("#theme-check {{ background-color: {bg}; color: {fg}; }}"));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, 800);
    }
    view.append_role("You");
    view.append_user("Show me the project files and update the report.\n");
    view.append_role("Agent");
    view.append_markdown("I checked the workspace.\n\n> this is a quoted line\n\n- first item\n- second item\n\n`inline code` and **bold**.\n");
    for index in 0..5 {
        let card = view.add_tool("read_file", &format!("{{\"path\":\"file-{index}.rs\"}}"));
        view.set_tool_result(&card, &format!("contents of file {index}"));
    }
    view.add_actions(&MessageActions {
        copy: Some(Rc::new(|| {})),
        thumbs_up: Some(Rc::new(|| {})),
        thumbs_down: Some(Rc::new(|| {})),
        branch: Some(Rc::new(|| {})),
    });

    let window = gtk::Window::builder().title("theme check").default_width(900).default_height(760).build();
    window.set_child(Some(&view.text));
    window.present();
    let path = out.clone();
    let text = view.text.clone();
    let main_loop = gtk::glib::MainLoop::new(None, false);
    let main_loop_done = main_loop.clone();
    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
        let width = text.width().max(1);
        let height = text.height().max(1);
        let paintable = gtk::WidgetPaintable::new(Some(&text));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, width as f64, height as f64);
        if let Some(node) = snapshot.to_node() {
            if let Some(native) = text.native() {
                if let Some(renderer) = native.renderer() {
                    let texture = renderer.render_texture(&node, None);
                    let _ = texture.save_to_png(&path);
                    println!("wrote {path} {width}x{height}");
                }
            }
        }
        main_loop_done.quit();
    });
    main_loop.run();
    Ok(())
}
