//! Shared app-shell helpers for GTK harness applications.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk4 as gtk;
use gtk::prelude::*;
use libadwaita as adw;

pub fn last_session_path(data_dir: &Path) -> PathBuf {
    data_dir.join("last-session")
}

pub fn load_last_session(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(last_session_path(data_dir))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn save_last_session(data_dir: &Path, id: &str) {
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(last_session_path(data_dir), format!("{id}\n"));
}

pub fn clear_last_session(data_dir: &Path) {
    let _ = std::fs::remove_file(last_session_path(data_dir));
}

pub fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn prompt_text<F: FnOnce(String) + 'static>(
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn escapes_html_text() {
        assert_eq!(html_escape("a < b & c > d"), "a &lt; b &amp; c &gt; d");
    }

    #[test]
    fn session_pointer_round_trips() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "harness-gtk-session-{}-{nonce}",
            std::process::id()
        ));
        save_last_session(&directory, "session-123");
        assert_eq!(
            load_last_session(&directory).as_deref(),
            Some("session-123")
        );
        clear_last_session(&directory);
        assert_eq!(load_last_session(&directory), None);
        let _ = std::fs::remove_dir_all(directory);
    }
}
