//! Shared GTK appearance settings helpers.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;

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
