//! Shared GTK command palette.

use std::rc::Rc;

use adw::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;

fn command_matches(name: &str, query: &str) -> bool {
    query.is_empty() || name.to_lowercase().contains(query)
}

fn fill_palette(list: &gtk::ListBox, commands: &Rc<Vec<(String, Box<dyn Fn()>)>>, query: &str) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let query = query.to_lowercase();
    for (index, (name, _)) in commands.iter().enumerate() {
        if !command_matches(name, &query) {
            continue;
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&gtk::Label::new(Some(name))));
        row.set_widget_name(&index.to_string());
        list.append(&row);
    }
}

pub fn show_command_palette(
    parent: &impl IsA<gtk::Window>,
    commands: Vec<(String, Box<dyn Fn()>)>,
) {
    let window = adw::Window::builder()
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
    let list_activate = list.clone();
    search.connect_activate(move |_| {
        if let Some(row) = list_activate.row_at_index(0) {
            list_activate.emit_by_name::<()>("row-activated", &[&row]);
        }
    });
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    window.set_content(Some(&toolbar));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_commands_case_insensitively() {
        assert!(command_matches("Open settings", "settings"));
        assert!(command_matches("Open settings", ""));
        assert!(!command_matches("Open settings", "provider"));
    }
}
