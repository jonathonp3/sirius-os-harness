//! Visual test screen for the Light, Dark, and Golden Sand theme method.
//!
//! Run with:
//!   cargo run -p harness-gtk --example theme_lab -- golden-sand
//!   cargo run -p harness-gtk --example theme_lab -- light
//!   cargo run -p harness-gtk --example theme_lab -- dark

use gtk4 as gtk;
use libadwaita as adw;
use adw::prelude::*;
use sourceview5 as gsv;
use sourceview5::prelude::*;

use harness_gtk::theme::{self, ThemeKind};
use harness_gtk::view::ChatView;

fn theme_from_arg(value: Option<&str>) -> ThemeKind {
    match value.unwrap_or("golden-sand").to_ascii_lowercase().replace('_', "-").as_str() {
        "light" => ThemeKind::Light,
        "dark" => ThemeKind::Dark,
        "cobalt-light" => ThemeKind::CobaltLight,
        "cobalt-dark" => ThemeKind::CobaltDark,
        _ => ThemeKind::GoldenSand,
    }
}

fn apply(kind: ThemeKind, provider: &gtk::CssProvider, view: &ChatView) {
    let spec = kind.spec();
    provider.load_from_data(&spec.css());
    view.apply_palette(spec.chat_palette());
    adw::StyleManager::default().set_color_scheme(if spec.dark {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    });
    theme::apply_composer_scheme(match kind {
        ThemeKind::Light => theme::ComposerScheme::Light,
        ThemeKind::Dark => theme::ComposerScheme::Dark,
        ThemeKind::GoldenSand => theme::ComposerScheme::GoldenSand,
        ThemeKind::CobaltLight => theme::ComposerScheme::CobaltLight,
        ThemeKind::CobaltDark => theme::ComposerScheme::CobaltDark,
    });
}

fn settings_pane() -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();

    let appearance = adw::PreferencesGroup::new();
    appearance.set_title("Appearance");
    let theme_row = adw::ActionRow::new();
    theme_row.set_title("Semantic theme");
    theme_row.set_subtitle("The same tokens color cards, text, controls, and transcript highlights");
    appearance.add(&theme_row);
    let switch = adw::SwitchRow::new();
    switch.set_title("Readable labels");
    switch.set_subtitle("Secondary text and controls should remain legible on every surface");
    switch.set_active(true);
    appearance.add(&switch);
    page.add(&appearance);

    let highlights = adw::PreferencesGroup::new();
    highlights.set_title("Highlight samples");
    let row = adw::ActionRow::new();
    row.set_title("Headings, bold, links, code");
    row.set_subtitle("Use the transcript pane to compare emphasis and inline-code contrast");
    let button = gtk::Button::with_label("Action");
    button.set_valign(gtk::Align::Center);
    row.add_suffix(&button);
    highlights.add(&row);
    page.add(&highlights);

    page
}

fn main() -> anyhow::Result<()> {
    gtk::init()?;
    adw::init()?;

    let initial = theme_from_arg(std::env::args().nth(1).as_deref());
    let provider = gtk::CssProvider::new();
    let widget_provider = gtk::CssProvider::new();
    widget_provider.load_from_data(theme::WIDGET_CSS);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        gtk::style_context_add_provider_for_display(&display, &widget_provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    }

    let window = gtk::Window::builder()
        .title("Harness Theme Lab")
        .default_width(1160)
        .default_height(760)
        .build();
    let header = adw::HeaderBar::new();
    let picker = gtk::DropDown::from_strings(&["Light", "Dark", "Golden Sand", "Cobalt Light", "Cobalt Dark"]);
    picker.set_selected(match initial {
        ThemeKind::Light => 0,
        ThemeKind::Dark => 1,
        ThemeKind::GoldenSand => 2,
        ThemeKind::CobaltLight => 3,
        ThemeKind::CobaltDark => 4,
    });
    header.set_title_widget(Some(&picker));

    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_wide_handle(true);
    let settings = gtk::ScrolledWindow::builder().child(&settings_pane()).width_request(430).build();

    let view = ChatView::new_with_palette(initial.spec().chat_palette());
    view.append_role("You");
    view.append_user("Run `echo enabled | sudo tee /sys/bus/usb/devices/1-2/power/wakeup` and report any readability problems.\n");
    view.append_role("Agent");
    let default_markdown = "## Release review\n\n\
         The **build passed**, but the **highlights** and differences need to be clear.\n\n\
         - Run `cargo test`\n\
         - Check [the log](https://example.test/log)\n\n\
        1. Reset all GNOME settings to schema defaults:\n\
        2. Or reset selectively:\n\n\
        # Desktop behaviour\n\n\
         > A quoted note should stay distinct from body text.\n\n\
         ```bash\n\
         #!/bin/bash\n\
         # Create the wakeup.sh script with the specified content\n\
         sudo tee /opt/suspend/wakeup.sh > /dev/null <<'EOF'\n\
         #!/bin/bash\n\
         EOF\n\
         ```\n\n\
         Inline `code` should rely on color, not a filled chip.\n";
    let markdown = std::env::var_os("THEME_LAB_MARKDOWN")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_else(|| default_markdown.to_string());
    view.append_markdown(&markdown);
    let card = view.add_tool("read_file", "{\"path\":\"crates/harness-gtk/src/theme.rs\"}");
    view.set_tool_result(&card, "theme tokens loaded");
    let tools = view.tools.clone();
    let chat = gtk::Box::new(gtk::Orientation::Vertical, 6);
    chat.append(&tools);
    chat.append(&view.text);
    let chat_scroll = gtk::ScrolledWindow::builder().child(&chat).vexpand(true).hexpand(true).build();
    view.attach_scroll(&chat_scroll);

    let composer_buffer = gsv::Buffer::new(None);
    composer_buffer.set_highlight_syntax(true);
    composer_buffer.set_text("#!/bin/bash\n# Create the wakeup.sh script\nsudo tee /opt/suspend/wakeup.sh > /dev/null <<'EOF'\n#!/bin/bash\nEOF\n");
    theme::register_composer(&composer_buffer);
    let composer = gsv::View::new();
    composer.set_buffer(Some(&composer_buffer));
    composer.set_monospace(true);
    let composer_scroll = gtk::ScrolledWindow::builder().child(&composer).min_content_height(130).build();
    let right = gtk::Box::new(gtk::Orientation::Vertical, 6);
    right.append(&chat_scroll);
    right.append(&composer_scroll);

    paned.set_start_child(Some(&settings));
    paned.set_end_child(Some(&right));
    paned.set_resize_start_child(false);
    paned.set_shrink_start_child(false);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&paned));
    window.set_child(Some(&toolbar));

    let provider_picker = provider.clone();
    let view_picker = view.clone();
    picker.connect_selected_notify(move |row| {
        let kind = match row.selected() {
            0 => ThemeKind::Light,
            1 => ThemeKind::Dark,
            2 => ThemeKind::GoldenSand,
            3 => ThemeKind::CobaltLight,
            _ => ThemeKind::CobaltDark,
        };
        apply(kind, &provider_picker, &view_picker);
    });
    apply(initial, &provider, &view);
    window.present();

    let main_loop = gtk::glib::MainLoop::new(None, false);
    let quit_loop = main_loop.clone();
    window.connect_close_request(move |_| {
        quit_loop.quit();
        gtk::glib::Propagation::Proceed
    });
    main_loop.run();
    Ok(())
}
