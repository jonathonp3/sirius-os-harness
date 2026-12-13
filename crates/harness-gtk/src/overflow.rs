//! Responsive overflow menu for GTK toolbars.
//!
//! Secondary widgets stay in the toolbar while there is room and move into a
//! `view-more` popover when the window narrows. The widgets themselves are
//! reparented, so their existing click handlers, sensitivity and state keep
//! working without duplicating actions.

use std::cell::Cell;
use std::rc::Rc;

use gtk4 as gtk;
use gtk::prelude::*;

/// Install an overflow button at the end of `host` and move `secondary` into
/// its popover whenever the window is narrower than `threshold`.
pub fn install(
    window: &impl IsA<gtk::Window>,
    host: &gtk::Box,
    secondary: Vec<gtk::Widget>,
    threshold: i32,
    narrow_host_width: Option<i32>,
) -> gtk::MenuButton {
    let overflow = gtk::MenuButton::new();
    overflow.set_icon_name("view-more-symbolic");
    overflow.set_tooltip_text(Some("More actions"));
    overflow.add_css_class("flat");
    overflow.set_visible(false);

    let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
    menu.set_margin_top(6);
    menu.set_margin_bottom(6);
    menu.set_margin_start(6);
    menu.set_margin_end(6);
    menu.set_size_request(180, -1);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&menu));
    overflow.set_popover(Some(&popover));
    host.append(&overflow);

    let host = host.clone();
    let overflow_button = overflow.clone();
    let state = Rc::new(Cell::new(false));
    let apply: Rc<dyn Fn(bool)> = {
        let host = host.clone();
        let menu = menu.clone();
        let overflow_button = overflow_button.clone();
        let secondary = secondary.clone();
        let state = state.clone();
        Rc::new(move |narrow: bool| {
            if state.get() == narrow {
                return;
            }
            state.set(narrow);
            if narrow {
                if let Some(width) = narrow_host_width {
                    host.set_size_request(width, -1);
                }
                for widget in &secondary {
                    host.remove(widget);
                    widget.unparent();
                    widget.set_halign(gtk::Align::Fill);
                    widget.set_hexpand(true);
                    menu.append(widget);
                }
                overflow_button.set_visible(true);
            } else {
                overflow_button.popdown();
                overflow_button.set_visible(false);
                host.set_size_request(-1, -1);
                for widget in &secondary {
                    menu.remove(widget);
                    widget.unparent();
                    widget.set_halign(gtk::Align::Center);
                    widget.set_hexpand(false);
                    host.append(widget);
                }
                // Keep the overflow button last after restoring the group.
                host.remove(&overflow_button);
                overflow_button.unparent();
                host.append(&overflow_button);
            }
        })
    };

    let window = window.clone().upcast::<gtk::Window>();
    let apply_tick = apply.clone();
    window.add_tick_callback(move |window, _clock| {
        apply_tick(window.width() < threshold);
        gtk::glib::ControlFlow::Continue
    });

    overflow
}
