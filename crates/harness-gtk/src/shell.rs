//! Shared GTK main-window shell pieces.

use adw::prelude::*;
use gtk4 as gtk;
use harness_engine::workspaces::Workspace;
use libadwaita as adw;

pub struct ShellHeader {
    pub header: adw::HeaderBar,
    pub sidebar_toggle: gtk::ToggleButton,
    pub chat_title: gtk::Label,
    pub workspace_combo: gtk::ComboBoxText,
    pub add_workspace: gtk::Button,
    pub remove_workspace: gtk::Button,
    pub new_chat: gtk::Button,
    pub actions: gtk::Box,
}

pub struct SidebarShell {
    pub sidebar: gtk::Box,
    pub heading: gtk::Label,
    pub search: gtk::SearchEntry,
}

pub struct SessionActions {
    pub select_all: gtk::Button,
    pub rename: gtk::Button,
    pub pin: gtk::Button,
    pub delete: gtk::Button,
}

pub fn sidebar_shell() -> SidebarShell {
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar.set_width_request(270);
    sidebar.set_size_request(270, -1);
    sidebar.set_hexpand(false);
    let heading = gtk::Label::new(Some("Chats"));
    heading.set_xalign(0.0);
    heading.set_margin_start(10);
    heading.set_margin_top(8);
    heading.add_css_class("heading");
    sidebar.append(&heading);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search chats…"));
    search.set_margin_start(8);
    search.set_margin_end(8);
    search.set_margin_bottom(4);
    sidebar.append(&search);
    SidebarShell { sidebar, heading, search }
}

pub fn session_actions() -> SessionActions {
    let button = |icon: &str, tooltip: &str| {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("flat");
        button.set_tooltip_text(Some(tooltip));
        button
    };
    SessionActions {
        select_all: button("edit-select-all-symbolic", "Select all chats"),
        rename: button("document-edit-symbolic", "Rename selected chat"),
        pin: button("view-pin-symbolic", "Pin or unpin selected chat"),
        delete: button("user-trash-symbolic", "Delete selected chats"),
    }
}

pub fn connect_sidebar_toggle(
    sidebar: &gtk::Box,
    toggle: &gtk::ToggleButton,
    split: Option<(&gtk::Paned, i32)>,
) {
    let sidebar = sidebar.clone();
    let split = split.map(|(split, position)| (split.clone(), position));
    toggle.connect_toggled(move |button| {
        sidebar.set_visible(button.is_active());
        if button.is_active() {
            if let Some((split, position)) = &split {
                split.set_position(*position);
            }
        }
    });
}

pub fn shell_header(
    workspaces: &[Workspace],
    workspace_id: &str,
    all_workspaces: Option<&str>,
    title_tooltip: Option<&str>,
    title_width_chars: i32,
) -> ShellHeader {
    let header = adw::HeaderBar::new();
    let chat_title = gtk::Label::new(Some("New chat"));
    chat_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    chat_title.set_max_width_chars(title_width_chars);
    if let Some(tooltip) = title_tooltip {
        chat_title.set_tooltip_text(Some(tooltip));
    }
    header.set_title_widget(Some(&chat_title));

    let sidebar_toggle = gtk::ToggleButton::new();
    sidebar_toggle.set_icon_name("sidebar-show-symbolic");
    sidebar_toggle.set_active(true);
    sidebar_toggle.set_tooltip_text(Some("Toggle chat sidebar"));
    header.pack_start(&sidebar_toggle);

    let workspace_combo = gtk::ComboBoxText::new();
    workspace_combo.set_tooltip_text(Some("Workspace"));
    if let Some(all) = all_workspaces {
        workspace_combo.append(Some(all), "All workspaces");
    }
    for item in workspaces {
        workspace_combo.append(Some(&item.id), &item.name);
    }
    workspace_combo.set_active_id(Some(workspace_id));
    header.pack_start(&workspace_combo);

    let add_workspace = gtk::Button::from_icon_name("folder-new-symbolic");
    add_workspace.set_tooltip_text(Some("Add an existing folder as a workspace"));
    header.pack_start(&add_workspace);
    let remove_workspace = gtk::Button::from_icon_name("user-trash-symbolic");
    remove_workspace.set_tooltip_text(Some("Remove the selected workspace"));
    let can_remove = all_workspaces.map_or(true, |all| workspace_id != all)
        && workspaces
            .iter()
            .any(|item| item.id == workspace_id && !item.builtin);
    remove_workspace.set_sensitive(can_remove);
    header.pack_start(&remove_workspace);

    let new_chat = gtk::Button::from_icon_name("list-add-symbolic");
    new_chat.set_tooltip_text(Some("New chat"));
    header.pack_start(&new_chat);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    header.pack_end(&actions);
    ShellHeader {
        header,
        sidebar_toggle,
        chat_title,
        workspace_combo,
        add_workspace,
        remove_workspace,
        new_chat,
        actions,
    }
}
