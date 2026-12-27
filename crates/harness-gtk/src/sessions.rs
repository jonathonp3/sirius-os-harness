//! Shared session sidebar list rendering.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk4 as gtk;
use harness_engine::session::SessionSummary;
use libadwaita as adw;

#[derive(Clone, Copy)]
pub struct SessionListOptions {
    pub margin: bool,
    pub max_width_chars: i32,
    pub show_snippets: bool,
    pub show_search_hint: bool,
}

impl Default for SessionListOptions {
    fn default() -> Self {
        Self {
            margin: true,
            max_width_chars: 26,
            show_snippets: true,
            show_search_hint: true,
        }
    }
}

pub fn session_visible(
    session: &SessionSummary,
    workspace_id: &str,
    query: &str,
    hits: &HashMap<String, String>,
) -> bool {
    let matches_workspace = workspace_id == "all"
        || session.pinned
        || session.workspace == workspace_id
        || (workspace_id == "home" && session.workspace.is_empty());
    let query = query.trim().to_lowercase();
    matches_workspace
        && (query.is_empty()
            || session.title.to_lowercase().contains(&query)
            || hits.contains_key(&session.id))
}

pub fn fill_session_list<F>(
    list: &gtk::ListBox,
    sessions: &[SessionSummary],
    selected: &HashSet<String>,
    workspace_id: &str,
    query: &str,
    hits: &HashMap<String, String>,
    searching: bool,
    options: SessionListOptions,
    on_toggle: F,
) where
    F: Fn(&str, bool) + 'static,
{
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let query = query.trim().to_lowercase();
    if options.show_search_hint && searching && !query.is_empty() {
        let hint = gtk::Label::new(Some("Searching messages…"));
        hint.set_xalign(0.0);
        hint.set_margin_start(8);
        hint.set_margin_end(8);
        hint.set_margin_top(4);
        hint.add_css_class("dim-label");
        hint.add_css_class("caption");
        list.append(&hint);
    }
    let mut sessions = sessions.to_vec();
    sessions.sort_by_key(|session| (!session.pinned, Reverse(session.updated_at)));
    let on_toggle = Rc::new(on_toggle);
    for summary in sessions
        .into_iter()
        .filter(|summary| session_visible(summary, workspace_id, &query, hits))
    {
        let label = gtk::Label::new(Some(&summary.title));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        if options.max_width_chars > 0 {
            label.set_max_width_chars(options.max_width_chars);
        }
        let title_box = gtk::Box::new(gtk::Orientation::Vertical, 1);
        title_box.set_hexpand(true);
        title_box.append(&label);
        if options.show_snippets {
            if let Some(snippet) = hits.get(&summary.id) {
                let snippet_label = gtk::Label::new(Some(snippet));
                snippet_label.set_xalign(0.0);
                snippet_label.set_hexpand(true);
                snippet_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                if options.max_width_chars > 0 {
                    snippet_label.set_max_width_chars(options.max_width_chars);
                }
                snippet_label.set_tooltip_text(Some(snippet));
                snippet_label.add_css_class("dim-label");
                snippet_label.add_css_class("caption");
                title_box.append(&snippet_label);
            }
        }
        let check = gtk::CheckButton::new();
        check.set_active(selected.contains(&summary.id));
        let toggle = on_toggle.clone();
        let id = summary.id.clone();
        check.connect_toggled(move |check| {
            toggle(&id, check.is_active());
        });
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if options.margin {
            content.set_margin_top(5);
            content.set_margin_bottom(5);
            content.set_margin_start(8);
            content.set_margin_end(8);
        }
        content.append(&check);
        content.append(&title_box);
        if summary.pinned {
            let pin = gtk::Image::from_icon_name("view-pin-symbolic");
            pin.set_pixel_size(12);
            pin.set_tooltip_text(Some("Pinned"));
            pin.add_css_class("accent");
            content.append(&pin);
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_widget_name(&summary.id);
        list.append(&row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn visibility_respects_workspace_pin_search_and_hits() {
        let empty = HashMap::new();
        assert!(session_visible(
            &summary("a", "home", false),
            "all",
            "",
            &empty
        ));
        assert!(session_visible(
            &summary("p", "other", true),
            "ws-1",
            "",
            &empty
        ));
        assert!(!session_visible(
            &summary("q", "other", false),
            "ws-1",
            "",
            &empty
        ));
        assert!(session_visible(
            &summary("legacy", "", false),
            "home",
            "",
            &empty
        ));
        assert!(!session_visible(
            &summary("legacy", "", false),
            "ws-1",
            "",
            &empty
        ));
        let mut hits = HashMap::new();
        hits.insert("x".to_string(), "snippet".to_string());
        assert!(session_visible(
            &summary("x", "home", false),
            "all",
            "nope",
            &hits
        ));
    }
}
