//! Shared provider-manager GUI for GTK harness applications.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4 as gtk;
use harness_engine::provider_manager::{self, DiscoveredModel, ManagedModel, ManagedProvider};
use libadwaita as adw;

#[derive(Clone)]
pub struct ProviderManagerUi {
    pub path: PathBuf,
    pub discover: Rc<dyn Fn(&str, Option<&str>) -> anyhow::Result<Vec<DiscoveredModel>>>,
    pub on_changed: Rc<dyn Fn()>,
}

fn parse_provider_models(text: &str) -> Vec<ManagedModel> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| {
            let mut parts = line.split('|').map(str::trim);
            let id = parts.next()?.to_string();
            if id.is_empty() { return None; }
            let name = parts.next().unwrap_or("").to_string();
            let context = parts.next().and_then(|value| value.parse::<usize>().ok());
            let max = parts.next().and_then(|value| value.parse::<u32>().ok());
            Some(ManagedModel { id, name, context_window: context, max_tokens: max })
        })
        .collect()
}

fn open_provider_form(
    parent: &impl IsA<gtk::Window>,
    manager: &impl IsA<gtk::Window>,
    ui: &Rc<ProviderManagerUi>,
    existing: Option<ManagedProvider>,
) {
    let window = adw::Window::builder().title("Model provider").transient_for(manager).modal(true).default_width(560).default_height(500).build();
    let header = adw::HeaderBar::new();
    let cancel = gtk::Button::with_label("Cancel");
    let delete = gtk::Button::with_label("Delete provider");
    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    delete.set_visible(existing.is_some());
    delete.add_css_class("destructive-action");
    header.pack_start(&cancel); header.pack_start(&delete); header.pack_end(&save);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.set_margin_top(12); body.set_margin_bottom(12); body.set_margin_start(12); body.set_margin_end(12);
    let id = gtk::Entry::new(); id.set_text(existing.as_ref().map(|p| p.id.as_str()).unwrap_or(""));
    id.set_editable(existing.is_none());
    let display = gtk::Entry::new(); display.set_text(existing.as_ref().map(|p| p.display_name.as_str()).unwrap_or(""));
    let base = gtk::Entry::new(); base.set_text(existing.as_ref().map(|p| p.base_url.as_str()).unwrap_or("https://"));
    let key = gtk::Entry::new(); key.set_visibility(false); key.set_placeholder_text(Some("leave blank to keep saved key"));
    let models = gtk::TextView::new();
    models.set_wrap_mode(gtk::WrapMode::WordChar);
    models.buffer().set_text(&existing.as_ref().map(|p| p.models.iter().map(|m| format!("{} | {} | {} | {}", m.id, m.name, m.context_window.unwrap_or(131072), m.max_tokens.unwrap_or(8192))).collect::<Vec<_>>().join("
")).unwrap_or_default());
    let scroller = gtk::ScrolledWindow::builder().child(&models).min_content_height(120).build();
    let model_order_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let move_up = gtk::Button::with_label("Move model up");
    let move_down = gtk::Button::with_label("Move model down");
    model_order_row.append(&move_up); model_order_row.append(&move_down);
    for (label, widget) in [("Provider ID", id.clone().upcast::<gtk::Widget>()), ("Display name", display.clone().upcast()), ("Base URL", base.clone().upcast()), ("API protocol", gtk::Label::new(Some("OpenAI Chat Completions")).upcast()), ("API key", key.clone().upcast()), ("Models · id | name | context | max output", scroller.clone().upcast())] {
        let label = gtk::Label::new(Some(label)); label.set_xalign(0.0); label.add_css_class("dim-label");
        body.append(&label); body.append(&widget);
    }
    let body_scroll = gtk::ScrolledWindow::builder().child(&body).vexpand(true).build();
    let fetch = gtk::Button::with_label("Fetch available models");
    body.append(&fetch);
    let discovered_list = gtk::ListBox::new();
    let discovered_search = gtk::SearchEntry::new();
    discovered_search.set_placeholder_text(Some("Search discovered models, e.g. nemo free"));
    let list_filter = discovered_list.clone();
    discovered_search.connect_search_changed(move |entry| {
        let query = entry.text().to_lowercase();
        let terms: Vec<String> = query.split_whitespace().map(str::to_string).collect();
        let mut child = list_filter.first_child();
        while let Some(widget) = child {
            if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() {
                let haystack = row.widget_name().to_lowercase();
                row.set_visible(terms.iter().all(|term| haystack.contains(term)));
            }
            child = widget.next_sibling();
        }
    });
    let discovered_scroll = gtk::ScrolledWindow::builder().child(&discovered_list).min_content_height(100).max_content_height(180).build();
    let apply_discovered = gtk::Button::with_label("Apply selected models");
    apply_discovered.set_sensitive(false);
    let discovered_checks: Rc<RefCell<Vec<(ManagedModel, gtk::CheckButton)>>> = Rc::new(RefCell::new(Vec::new()));
    let ui_fetch = ui.clone(); let base_fetch = base.clone(); let key_fetch = key.clone(); let models_fetch = models.clone(); let window_fetch = window.clone(); let existing_id = existing.as_ref().map(|provider| provider.id.clone());
    let list_fetch = discovered_list.clone(); let checks_fetch = discovered_checks.clone(); let apply_fetch = apply_discovered.clone(); let scroll_fetch = body_scroll.clone();
    fetch.connect_clicked(move |_| {
        let base_url = base_fetch.text().to_string();
        let key_value = key_fetch.text().to_string();
        let key_value = if key_value.trim().is_empty() { existing_id.as_deref().and_then(provider_manager::keychain_get).unwrap_or_default() } else { key_value };
        match (ui_fetch.discover)(&base_url, Some(key_value.as_str()).filter(|value| !value.trim().is_empty())) {
            Ok(found) => {
                while let Some(child) = list_fetch.first_child() { list_fetch.remove(&child); }
                let mut checks = checks_fetch.borrow_mut(); checks.clear();
                let existing_text = models_fetch.buffer().text(&models_fetch.buffer().start_iter(), &models_fetch.buffer().end_iter(), true).to_string();
                let existing_ids: std::collections::HashSet<String> = parse_provider_models(&existing_text).into_iter().map(|model| model.id).collect();
                for model in found {
                    let check = gtk::CheckButton::new();
                    check.set_active(existing_ids.contains(&model.id));
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    row.set_margin_top(4); row.set_margin_bottom(4);
                    row.append(&check);
                    let id = gtk::Label::new(Some(&model.id)); id.set_xalign(0.0); id.set_hexpand(true);
                    row.append(&id);
                    let item = gtk::ListBoxRow::new(); item.set_widget_name(&model.id); item.set_child(Some(&row));
                    list_fetch.append(&item);
                    checks.push((ManagedModel { id: model.id, name: model.name, context_window: model.context_window, max_tokens: model.max_tokens }, check));
                }
                apply_fetch.set_sensitive(true);
                let adjustment = scroll_fetch.vadjustment();
                adjustment.set_value(adjustment.upper());
            }
            Err(error) => {
                let dialog = adw::MessageDialog::new(Some(&window_fetch), Some("Model discovery failed"), Some(&format!("{error:#}")));
                dialog.add_response("close", "Close"); dialog.present();
            }
        }
    });
    let fetch_base = fetch.clone(); let fetch_key = fetch.clone();
    base.connect_activate(move |_| fetch_base.emit_clicked());
    key.connect_activate(move |_| fetch_key.emit_clicked());
    let fetch_controller = fetch.clone(); let base_controller = base.clone(); let key_controller = key.clone();
    let key_events = gtk::EventControllerKey::new();
    key_events.set_propagation_phase(gtk::PropagationPhase::Capture);
    key_events.connect_key_pressed(move |_, key, _, _| {
        if (key == gtk::gdk::Key::Return || key == gtk::gdk::Key::KP_Enter)
            && (base_controller.has_focus() || key_controller.has_focus())
        {
            fetch_controller.emit_clicked();
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    window.add_controller(key_events);
    let checks_apply = discovered_checks.clone(); let models_apply = models.clone();
    apply_discovered.connect_clicked(move |_| {
        let selected: Vec<ManagedModel> = checks_apply.borrow().iter().filter(|(_, check)| check.is_active()).map(|(model, _)| model.clone()).collect();
        let text = selected.iter().map(|model| format!("{} | {} | {} | {}", model.id, model.name, model.context_window.unwrap_or(131072), model.max_tokens.unwrap_or(8192))).collect::<Vec<_>>().join("\n");
        models_apply.buffer().set_text(&text);
    });
    let discovered_label = gtk::Label::new(Some("Discovered models")); discovered_label.set_xalign(0.0); discovered_label.add_css_class("dim-label");
    body.append(&discovered_label); body.append(&discovered_search); body.append(&discovered_scroll); body.append(&apply_discovered);
    let models_up = models.clone();
    move_up.connect_clicked(move |_| {
        let buffer = models_up.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string();
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        let line = iter.line() as usize;
        if line > 0 && line < lines.len() {
            lines.swap(line, line - 1);
            buffer.set_text(&lines.join("\n"));
            if let Some(next) = buffer.iter_at_line((line - 1) as i32) { buffer.place_cursor(&next); }
        }
    });
    let models_down = models.clone();
    move_down.connect_clicked(move |_| {
        let buffer = models_down.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string();
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        let line = iter.line() as usize;
        if line + 1 < lines.len() {
            lines.swap(line, line + 1);
            buffer.set_text(&lines.join("\n"));
            if let Some(next) = buffer.iter_at_line((line + 1) as i32) { buffer.place_cursor(&next); }
        }
    });
    body.append(&model_order_row);
    let content = adw::ToolbarView::new(); content.add_top_bar(&header); content.set_content(Some(&body_scroll));
    window.set_content(Some(&content));
    window.set_resizable(true);
    let ui_save = ui.clone(); let parent_save = parent.clone(); let manager_save = manager.clone(); let window_save = window.clone(); let checks_save = discovered_checks.clone();
    save.connect_clicked(move |_| {
        let id_value = id.text().to_string();
        let mut models_value = parse_provider_models(&models.buffer().text(&models.buffer().start_iter(), &models.buffer().end_iter(), true).to_string());
        for (model, check) in checks_save.borrow().iter() {
            let present = models_value.iter().any(|item| item.id == model.id);
            if check.is_active() && !present { models_value.push(model.clone()); }
            else if !check.is_active() && present { models_value.retain(|item| item.id != model.id); }
        }
        let provider = ManagedProvider {
            id: id_value.trim().to_string(),
            display_name: if display.text().trim().is_empty() { id_value.trim().to_string() } else { display.text().to_string() },
            base_url: base.text().to_string(),
            api: "openai-completions".to_string(),
            api_key_env: String::new(),
            key_present: false,
            models: models_value,
        };
        if let Err(error) = provider_manager::save(&ui_save.path, &provider, Some(key.text().as_str()).filter(|value| !value.trim().is_empty())) {
            let dialog = adw::MessageDialog::new(Some(&window_save), Some("Could not save provider"), Some(&format!("{error:#}")));
            dialog.add_response("close", "Close"); dialog.present(); return;
        }
        (ui_save.on_changed)();
        window_save.close();
        let manager_defer = manager_save.clone(); let parent_defer = parent_save.clone(); let ui_defer = ui_save.clone();
        gtk::glib::idle_add_local_once(move || {
            manager_defer.close();
            show_provider_manager(&parent_defer, &ui_defer);
        });
    });
    let window_cancel = window.clone();
    cancel.connect_clicked(move |_| window_cancel.close());
    if let Some(provider_id) = existing.as_ref().map(|provider| provider.id.clone()) {
        let parent_delete = parent.clone(); let manager_delete = manager.clone(); let ui_delete = ui.clone(); let window_delete = window.clone();
        delete.connect_clicked(move |_| {
            let dialog = adw::MessageDialog::new(Some(&window_delete), Some("Delete provider?"), Some(&format!("Delete provider “{provider_id}” and all of its models?")));
            dialog.add_response("cancel", "Cancel"); dialog.add_response("delete", "Delete");
            dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            let provider_id = provider_id.clone(); let ui_after = ui_delete.clone(); let parent_after = parent_delete.clone(); let manager_after = manager_delete.clone(); let window_after = window_delete.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "delete" { return; }
                let _ = provider_manager::remove(&ui_after.path, &provider_id);
                (ui_after.on_changed)();
                window_after.close();
                manager_after.close();
                let parent_defer = parent_after.clone(); let ui_defer = ui_after.clone();
                gtk::glib::idle_add_local_once(move || show_provider_manager(&parent_defer, &ui_defer));
            });
            dialog.present();
        });
    }
    window.present();
}

fn move_managed_provider(parent: &impl IsA<gtk::Window>, manager: &impl IsA<gtk::Window>, ui: &Rc<ProviderManagerUi>, id: &str, delta: i32) {
    let mut providers = provider_manager::list(&ui.path).unwrap_or_default();
    let Some(position) = providers.iter().position(|provider| provider.id == id) else { return; };
    let target = position as i32 + delta;
    if target < 0 || target as usize >= providers.len() { return; }
    providers.swap(position, target as usize);
    let order: Vec<(String, Vec<String>)> = providers.iter().map(|provider| (provider.id.clone(), provider.models.iter().map(|model| model.id.clone()).collect())).collect();
    let _ = provider_manager::set_order(&ui.path, &order);
    let parent_defer = parent.clone(); let ui_defer = ui.clone();
    manager.close();
    gtk::glib::idle_add_local_once(move || show_provider_manager(&parent_defer, &ui_defer));
}

pub fn show_provider_manager(parent: &impl IsA<gtk::Window>, ui: &Rc<ProviderManagerUi>) {
    let window = adw::Window::builder().title("Model providers").transient_for(parent).modal(true).default_width(620).default_height(560).resizable(true).build();
    let header = adw::HeaderBar::new();
    let add = gtk::Button::with_label("Add provider");
    let gateway = gtk::Button::with_label("Add OpenRouter");
    header.pack_end(&add); header.pack_end(&gateway);
    let list = gtk::ListBox::new();
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    let path = ui.path.clone();
    let providers = provider_manager::list(&path).unwrap_or_default();
    if providers.is_empty() { let row = gtk::ListBoxRow::new(); row.set_child(Some(&gtk::Label::new(Some("No custom providers yet")))); list.append(&row); }
    for provider in providers {
        let row = gtk::ListBoxRow::new();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.set_margin_top(6); content.set_margin_bottom(6); content.set_margin_start(8); content.set_margin_end(8);
        let label = gtk::Label::new(Some(&format!("{} · {} · {} model(s) · key {}", provider.display_name, provider.id, provider.models.len(), if provider.key_present { "saved" } else { "missing" })));
        label.set_xalign(0.0); label.set_hexpand(true);
        let up = gtk::Button::with_label("↑");
        let down = gtk::Button::with_label("↓");
        let edit = gtk::Button::with_label("Edit");
        let remove = gtk::Button::with_label("Remove");
        content.append(&label); content.append(&up); content.append(&down); content.append(&edit); content.append(&remove);
        row.set_child(Some(&content)); list.append(&row);
        let parent_edit = parent.clone(); let ui_edit = ui.clone(); let manager_edit = window.clone(); let provider_edit = provider.clone();
        edit.connect_clicked(move |_| open_provider_form(&parent_edit, &manager_edit, &ui_edit, Some(provider_edit.clone())));
        for (button, delta) in [(&up, -1), (&down, 1)] {
            let parent_move = parent.clone(); let ui_move = ui.clone(); let manager_move = window.clone(); let id_move = provider.id.clone();
            button.connect_clicked(move |_| move_managed_provider(&parent_move, &manager_move, &ui_move, &id_move, delta));
        }
        let ui_remove = ui.clone(); let parent_remove = parent.clone(); let manager_remove = window.clone(); let id_remove = provider.id.clone();
        remove.connect_clicked(move |_| {
            let dialog = adw::MessageDialog::new(Some(&manager_remove), Some("Remove provider?"), Some(&format!("Remove {} and its models?", id_remove)));
            dialog.add_response("cancel", "Cancel"); dialog.add_response("remove", "Remove");
            dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            let ui_after = ui_remove.clone(); let parent_after = parent_remove.clone(); let manager_after = manager_remove.clone(); let id_after = id_remove.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "remove" { return; }
                let _ = provider_manager::remove(&ui_after.path, &id_after);
                (ui_after.on_changed)();
                manager_after.close();
                let parent_defer = parent_after.clone(); let ui_defer = ui_after.clone();
                gtk::glib::idle_add_local_once(move || show_provider_manager(&parent_defer, &ui_defer));
            });
            dialog.present();
        });
    }
    let ui_add = ui.clone(); let parent_add = parent.clone(); let manager_add = window.clone();
    add.connect_clicked(move |_| open_provider_form(&parent_add, &manager_add, &ui_add, None));
    let ui_gateway = ui.clone(); let parent_gateway = parent.clone(); let manager_gateway = window.clone();
    gateway.connect_clicked(move |_| {
        let preset = ManagedProvider {
            id: "openrouter".into(), display_name: "OpenRouter gateway".into(),
            base_url: "https://openrouter.ai/api/v1".into(), api: "openai-completions".into(),
            api_key_env: String::new(), key_present: false,
            models: vec![ManagedModel { id: "openrouter/auto".into(), name: "OpenRouter Auto".into(), context_window: Some(200000), max_tokens: Some(8192) }],
        };
        open_provider_form(&parent_gateway, &manager_gateway, &ui_gateway, Some(preset));
    });
    let content = adw::ToolbarView::new(); content.add_top_bar(&header); content.set_content(Some(&scroll));
    window.set_content(Some(&content)); window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_model_rows() {
        let models = parse_provider_models(
            "model-a | Model A | 131072 | 8192\n\nmodel-b | Model B\ninvalid-name",
        );
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "model-a");
        assert_eq!(models[0].name, "Model A");
        assert_eq!(models[0].context_window, Some(131072));
        assert_eq!(models[0].max_tokens, Some(8192));
        assert_eq!(models[1].name, "Model B");
        assert!(models[1].context_window.is_none());
        assert_eq!(models[2].id, "invalid-name");
    }
}
