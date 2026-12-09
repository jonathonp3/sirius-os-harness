//! Approval dialog shared by the GTK apps.
//!
//! Tool arguments can be arbitrarily long. Putting them straight into a
//! MessageDialog body pushes the response buttons off the bottom of the
//! window, so the user cannot approve or deny. This builds a dialog with a
//! bounded, scrollable argument area and always-visible buttons.

use gtk4 as gtk;
use gtk::prelude::*;

/// Maximum height of the scrollable argument area, in pixels. Keeps the
/// dialog on screen even for a very large tool payload.
const ARGUMENT_VIEWPORT_HEIGHT: i32 = 220;

/// Maximum characters shown in the one-line summary before truncation.
const SUMMARY_LIMIT: usize = 160;

/// One-line summary of a tool call for the dialog heading.
///
/// Collapses whitespace and truncates, so a multi-kilobyte command does not
/// become the dialog title.
pub fn approval_summary(arguments: &str) -> String {
    let collapsed = arguments.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return String::new();
    }
    let capped = if collapsed.chars().count() > SUMMARY_LIMIT {
        let mut short: String = collapsed.chars().take(SUMMARY_LIMIT - 1).collect();
        short.push('…');
        short
    } else {
        collapsed
    };
    capped
}

/// Present an approval dialog and call `respond` with the decision.
///
/// `respond` receives `true` for approve/until-done and `false` for deny, plus
/// whether the decision should apply for the rest of the session.
pub fn present_approval<F>(
    parent: &impl IsA<gtk::Window>,
    name: &str,
    arguments: &str,
    reason: &str,
    respond: F,
) where
    F: Fn(bool, bool) + 'static,
{
    let dialog = gtk::Window::builder()
        .title("Approval required")
        .modal(true)
        .transient_for(parent)
        .default_width(560)
        .resizable(false)
        .build();
    dialog.add_css_class("approval-dialog");

    let respond = std::rc::Rc::new(respond);
    let close = {
        let dialog = dialog.clone();
        move || {
            dialog.close();
        }
    };

    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("approval-body");

    // Header: tool name plus a one-line summary of the call.
    let heading = gtk::Label::new(Some(name));
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    outer.append(&heading);

    let summary = approval_summary(arguments);
    if !summary.is_empty() {
        let summary_label = gtk::Label::new(Some(&summary));
        summary_label.set_xalign(0.0);
        summary_label.set_wrap(true);
        summary_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        summary_label.set_lines(2);
        summary_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        summary_label.add_css_class("dim-label");
        summary_label.add_css_class("caption");
        outer.append(&summary_label);
    }

    if !reason.trim().is_empty() {
        let reason_label = gtk::Label::new(Some(reason));
        reason_label.set_xalign(0.0);
        reason_label.set_wrap(true);
        reason_label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        reason_label.add_css_class("approval-reason");
        outer.append(&reason_label);
    }

    // Arguments in a bounded, scrollable monospace view so a huge payload
    // cannot stretch the dialog past the bottom of the screen.
    let args_view = gtk::TextView::new();
    args_view.set_editable(false);
    args_view.set_cursor_visible(false);
    args_view.set_monospace(true);
    args_view.set_wrap_mode(gtk::WrapMode::Char);
    args_view.buffer().set_text(arguments);
    args_view.add_css_class("approval-arguments");

    let scroll = gtk::ScrolledWindow::builder()
        .child(&args_view)
        .min_content_height(ARGUMENT_VIEWPORT_HEIGHT.min(120))
        .max_content_height(ARGUMENT_VIEWPORT_HEIGHT)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .build();
    outer.append(&scroll);

    // Buttons, always visible because they sit outside the scroll area.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    actions.set_halign(gtk::Align::End);
    actions.add_css_class("approval-actions");

    let deny = gtk::Button::with_label("Deny");
    deny.add_css_class("destructive-action");
    let until_done = gtk::Button::with_label("Until done");
    until_done.add_css_class("suggested-action");
    let allow = gtk::Button::with_label("Allow");
    actions.append(&deny);
    actions.append(&until_done);
    actions.append(&allow);
    outer.append(&actions);

    dialog.set_child(Some(&outer));

    {
        let respond = respond.clone();
        let close = close.clone();
        deny.connect_clicked(move |_| {
            respond(false, false);
            close();
        });
    }
    {
        let respond = respond.clone();
        let close = close.clone();
        until_done.connect_clicked(move |_| {
            respond(true, true);
            close();
        });
    }
    {
        let respond = respond.clone();
        let close = close.clone();
        allow.connect_clicked(move |_| {
            respond(true, false);
            close();
        });
    }

    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::approval_summary;

    #[test]
    fn summary_collapses_whitespace() {
        assert_eq!(approval_summary("a\n\n  b\tc"), "a b c");
    }

    #[test]
    fn summary_handles_empty() {
        assert_eq!(approval_summary("   \n\t "), "");
    }

    #[test]
    fn summary_truncates_long_input() {
        let long = "x".repeat(500);
        let summary = approval_summary(&long);
        assert_eq!(summary.chars().count(), 160);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn summary_keeps_short_input() {
        assert_eq!(approval_summary("git status"), "git status");
    }
}
