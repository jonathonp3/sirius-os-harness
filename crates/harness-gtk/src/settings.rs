//! Shared GTK appearance settings helpers.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;

pub fn font_index(family: &str) -> u32 {
    match family {
        "Sans" => 1,
        "Serif" => 2,
        "Monospace" => 3,
        _ => 0,
    }
}

pub fn font_family(index: u32) -> &'static str {
    match index {
        1 => "Sans",
        2 => "Serif",
        3 => "Monospace",
        _ => "System",
    }
}

pub fn zoom_index(percent: u32) -> u32 {
    match percent {
        80 => 0,
        90 => 1,
        110 => 3,
        120 => 4,
        _ => 2,
    }
}

pub fn zoom_percent(index: u32) -> u32 {
    match index {
        0 => 80,
        1 => 90,
        3 => 110,
        4 => 120,
        _ => 100,
    }
}

pub fn theme_setting_row(
    builtin_labels: &[&str],
    custom: &[crate::scheme::CustomScheme],
    selected: usize,
    on_change: impl Fn(usize) + 'static,
) -> adw::ComboRow {
    let mut labels: Vec<&str> = builtin_labels.to_vec();
    let custom_names: Vec<String> = custom.iter().map(|scheme| scheme.name.clone()).collect();
    labels.extend(custom_names.iter().map(String::as_str));
    let model = gtk::StringList::new(&labels);
    let row = adw::ComboRow::new();
    row.set_title("Theme");
    row.set_model(Some(&model));
    row.set_selected(selected as u32);
    row.connect_selected_notify(move |row| on_change(row.selected() as usize));
    row
}

pub struct SettingsShell {
    pub window: adw::Window,
    pub header: adw::HeaderBar,
    pub page: adw::PreferencesPage,
}

pub fn settings_window(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    width: i32,
    height: i32,
    modal: bool,
    close_button: bool,
    settings_class: bool,
) -> SettingsShell {
    let window = adw::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(modal)
        .default_width(width)
        .default_height(height)
        .build();
    if settings_class {
        window.add_css_class("settings-window");
    }
    let header = adw::HeaderBar::new();
    if close_button {
        let close = gtk::Button::with_label("Close");
        header.pack_end(&close);
        let window_close = window.clone();
        close.connect_clicked(move |_| window_close.close());
    }
    let page = adw::PreferencesPage::new();
    if settings_class {
        page.add_css_class("settings-page");
    }
    SettingsShell { window, header, page }
}

pub fn load_font_file(path: &Path) -> (String, u32) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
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

pub fn apply_font_file(
    provider: &Rc<RefCell<Option<gtk::CssProvider>>>,
    file: &Path,
    family: &str,
    size: u32,
) {
    let size = size.clamp(10, 28);
    let family_css = if family == "System" {
        "inherit".to_string()
    } else {
        family.to_string()
    };
    let css = format!("* {{ font-family: {family_css}; font-size: {size}pt; }}");
    if let Some(display) = gtk::gdk::Display::default() {
        if let Some(old) = provider.borrow_mut().take() {
            gtk::style_context_remove_provider_for_display(&display, &old);
        }
        let css_provider = gtk::CssProvider::new();
        css_provider.load_from_data(&css);
        gtk::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        *provider.borrow_mut() = Some(css_provider);
    }
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(file, format!("{family}|{size}"));
}

pub fn apply_zoom(percent: u32) {
    let percent = percent.clamp(80, 120);
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    if percent == 100 {
        settings.set_property("gtk-xft-dpi", 96 * 1024);
        return;
    }
    let dpi = (96.0 * (percent as f64 / 100.0) * 1024.0).round() as i32;
    settings.set_property("gtk-xft-dpi", dpi);
}

pub fn font_setting_rows(
    provider: Rc<RefCell<Option<gtk::CssProvider>>>,
    file: PathBuf,
) -> (adw::ComboRow, adw::ActionRow) {
    let font_model = gtk::StringList::new(&["System", "Sans", "Serif", "Monospace"]);
    let font_row = adw::ComboRow::new();
    font_row.set_title("Font");
    font_row.set_model(Some(&font_model));
    let saved = load_font_file(&file);
    font_row.set_selected(font_index(&saved.0));

    let size_spin = gtk::SpinButton::with_range(10.0, 28.0, 1.0);
    size_spin.set_value(saved.1 as f64);
    size_spin.set_valign(gtk::Align::Center);
    let size_row = adw::ActionRow::new();
    size_row.set_title("Font size");
    size_row.set_subtitle("Point size for the chosen font");
    size_row.add_suffix(&size_spin);

    let font_row_for_size = font_row.clone();
    let provider_for_size = provider.clone();
    let file_for_size = file.clone();
    size_spin.connect_value_changed(move |spin| {
        let family = font_family(font_row_for_size.selected());
        apply_font_file(
            &provider_for_size,
            &file_for_size,
            family,
            spin.value().round() as u32,
        );
    });
    let size_spin_for_font = size_spin.clone();
    font_row.connect_selected_notify(move |row| {
        let family = font_family(row.selected());
        apply_font_file(
            &provider,
            &file,
            family,
            size_spin_for_font.value().round() as u32,
        );
    });
    (font_row, size_row)
}

pub fn zoom_setting_row(
    current: u32,
    on_change: impl Fn(u32) + 'static,
) -> adw::ComboRow {
    let zoom_model = gtk::StringList::new(&["80%", "90%", "100%", "110%", "120%"]);
    let zoom_row = adw::ComboRow::new();
    zoom_row.set_title("Text size");
    zoom_row.set_subtitle("Scale text in this app");
    zoom_row.set_model(Some(&zoom_model));
    zoom_row.set_selected(zoom_index(current));
    zoom_row.connect_selected_notify(move |row| on_change(zoom_percent(row.selected())));
    zoom_row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_and_zoom_indices_round_trip() {
        for (family, index) in [("System", 0), ("Sans", 1), ("Serif", 2), ("Monospace", 3)] {
            assert_eq!(font_index(family), index);
            assert_eq!(font_family(index), family);
        }
        for (percent, index) in [(80, 0), (90, 1), (100, 2), (110, 3), (120, 4)] {
            assert_eq!(zoom_index(percent), index);
            assert_eq!(zoom_percent(index), percent);
        }
    }

    #[test]
    fn loads_font_file_defaults_and_clamps_size() {
        let path = std::env::temp_dir().join(format!(
            "harness-gtk-font-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert_eq!(load_font_file(&path), ("System".to_string(), 12));
        std::fs::write(&path, "Sans|99").unwrap();
        assert_eq!(load_font_file(&path), ("Sans".to_string(), 28));
        let _ = std::fs::remove_file(path);
    }
}
