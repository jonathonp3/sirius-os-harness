//! Reusable GTK chat renderer shared by the native harness apps.

use gtk4 as gtk;
use gtk::prelude::*;

#[derive(Clone)]
pub struct ChatView {
    pub text: gtk::TextView,
    pub tools: gtk::Box,
}

pub struct ToolCard {
    pub args: gtk::Label,
    pub result: gtk::Label,
    file: Option<(gtk::Label, String)>,
}

fn file_diff_stats(diff: &str) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("+++") || line.starts_with("---") { continue; }
        if line.starts_with('+') { added += 1; }
        else if line.starts_with('-') { removed += 1; }
    }
    (added, removed)
}

impl ChatView {
    pub fn new() -> Self {
        let text = gtk::TextView::new();
        text.set_editable(false);
        text.set_cursor_visible(false);
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let view = Self { text, tools };
        view.ensure_tags();
        view
    }

    fn ensure_tags(&self) {
        let buffer = self.text.buffer();
        if buffer.tag_table().lookup("role").is_some() { return; }
        buffer.create_tag(Some("role"), &[("weight", &700i32), ("foreground", &"#6b6b6b"), ("pixels-above-lines", &8i32)]);
        buffer.create_tag(Some("user-body"), &[("paragraph-background", &"#EEF2F7"), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        buffer.create_tag(Some("assistant-body"), &[("paragraph-background", &"#F7F4EF"), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        buffer.create_tag(Some("md-h1"), &[("weight", &800i32), ("scale", &1.6f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &10i32)]);
        buffer.create_tag(Some("md-h2"), &[("weight", &700i32), ("scale", &1.35f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &8i32)]);
        buffer.create_tag(Some("md-h3"), &[("weight", &700i32), ("scale", &1.15f64), ("foreground", &"#1f1f1f"), ("pixels-above-lines", &6i32)]);
        buffer.create_tag(Some("md-bold"), &[("weight", &700i32)]);
        buffer.create_tag(Some("md-code"), &[("family", &"monospace"), ("foreground", &"#005cc5"), ("background", &"#f3f3f3")]);
        buffer.create_tag(Some("md-inline-code"), &[("family", &"monospace"), ("foreground", &"#1f6f95"), ("background", &"#e8eef8")]);
        buffer.create_tag(Some("md-link"), &[("foreground", &"#0969da"), ("underline", &gtk::pango::Underline::Single)]);
    }

    pub fn clear(&self) {
        self.text.buffer().set_text("");
        while let Some(child) = self.tools.first_child() { self.tools.remove(&child); }
    }

    pub fn append_role(&self, role: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut end = buffer.end_iter();
        buffer.insert_with_tags_by_name(&mut end, &format!("\n{role}\n"), &["role"]);
    }

    pub fn append_text(&self, text: &str) {
        let mut end = self.text.buffer().end_iter();
        self.text.buffer().insert(&mut end, text);
    }

    pub fn append_user(&self, text: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut end = buffer.end_iter();
        buffer.insert_with_tags_by_name(&mut end, text, &["user-body"]);
        buffer.insert(&mut end, "\n");
    }

    pub fn begin_assistant(&self) -> gtk::TextMark {
        self.text.buffer().create_mark(None, &self.text.buffer().end_iter(), true)
    }

    pub fn append_markdown(&self, text: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut in_code = false;
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") { in_code = !in_code; continue; }
            if in_code {
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, &format!("{line}\n"), &["md-code"]);
                continue;
            }
            let (tag, content) = if let Some(value) = trimmed.strip_prefix("### ") { (Some("md-h3"), value) }
                else if let Some(value) = trimmed.strip_prefix("## ") { (Some("md-h2"), value) }
                else if let Some(value) = trimmed.strip_prefix("# ") { (Some("md-h1"), value) }
                else { (None, line) };
            if let Some(tag) = tag {
                let mut iter = buffer.end_iter();
                buffer.insert_with_tags_by_name(&mut iter, &format!("{content}\n"), &[tag]);
            } else {
                self.append_inline(content);
                let mut end = buffer.end_iter();
                buffer.insert(&mut end, "\n");
            }
        }
    }

    fn append_inline(&self, text: &str) {
        let buffer = self.text.buffer();
        let mut rest = text;
        while !rest.is_empty() {
            if let Some(start) = rest.find("**") {
                if let Some(end) = rest[start + 2..].find("**") {
                    if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, &rest[start + 2..start + 2 + end], &["md-bold"]);
                    rest = &rest[start + 2 + end + 2..];
                    continue;
                }
            }
            if let Some(start) = rest.find('`') {
                if let Some(end) = rest[start + 1..].find('`') {
                    if start > 0 { let mut iter = buffer.end_iter(); buffer.insert(&mut iter, &rest[..start]); }
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, &rest[start + 1..start + 1 + end], &["md-inline-code"]);
                    rest = &rest[start + 1 + end + 1..];
                    continue;
                }
            }
            let mut iter = buffer.end_iter();
            buffer.insert(&mut iter, rest);
            break;
        }
    }

    pub fn finish_assistant(&self, mark: &gtk::TextMark) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut start = buffer.iter_at_mark(mark);
        let mut end = buffer.end_iter();
        if start < end {
            let text = buffer.text(&start, &end, false).to_string();
            buffer.delete(&mut start, &mut end);
            let body_mark = buffer.create_mark(None, &start, true);
            self.append_markdown(&text);
            let body_start = buffer.iter_at_mark(&body_mark);
            let body_end = buffer.end_iter();
            buffer.apply_tag_by_name("assistant-body", &body_start, &body_end);
            buffer.delete_mark(&body_mark);
        }
        buffer.delete_mark(mark);
    }

    pub fn add_tool(&self, name: &str, arguments: &str) -> ToolCard {
        let args = gtk::Label::new(Some(arguments));
        args.set_xalign(0.0); args.set_wrap(true); args.set_selectable(true);
        let result = gtk::Label::new(Some(""));
        result.set_xalign(0.0); result.set_wrap(true); result.set_selectable(true);
        let parsed = serde_json::from_str::<serde_json::Value>(arguments).ok();
        let path = parsed.as_ref().and_then(|value| value.get("path")).and_then(|value| value.as_str()).map(str::to_string);
        let is_file = matches!(name, "write_file" | "edit_file");
        if is_file {
            if let Some(path) = path {
                let filename = std::path::Path::new(&path).file_name().map(|value| value.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
                let added = parsed.as_ref().and_then(|value| value.get("content")).and_then(|value| value.as_str()).map(|value| value.lines().count()).unwrap_or(0);
                let stats = gtk::Label::new(Some(&format!("+{added} −0")));
                stats.add_css_class("caption");
                let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                header.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
                let title = gtk::Label::new(Some(&filename)); title.set_xalign(0.0); title.set_hexpand(true); title.set_selectable(true);
                let copy = gtk::Button::from_icon_name("edit-copy-symbolic"); copy.add_css_class("flat");
                let path_copy = path.clone();
                copy.connect_clicked(move |_| { if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&path_copy); } });
                let open = gtk::Button::with_label("Open"); open.add_css_class("flat");
                let path_open = path.clone();
                open.connect_clicked(move |_| { let _ = std::process::Command::new("xdg-open").arg(&path_open).spawn(); });
                header.append(&title); header.append(&stats); header.append(&copy); header.append(&open);
                let details = gtk::Expander::new(Some("Details"));
                let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 4); detail_box.append(&args); detail_box.append(&result);
                details.set_child(Some(&detail_box));
                let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                body.set_margin_top(8); body.set_margin_bottom(8); body.set_margin_start(10); body.set_margin_end(10);
                body.append(&header); body.append(&details);
                let frame = gtk::Frame::new(None); frame.add_css_class("file-card"); frame.set_child(Some(&body));
                frame.set_margin_start(12); frame.set_margin_end(12); frame.set_margin_bottom(4);
                self.tools.append(&frame);
                return ToolCard { args, result, file: Some((stats, path)) };
            }
        }
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.append(&args); content.append(&result);
        let expander = gtk::Expander::new(Some(&format!("Tool: {name}"))); expander.set_child(Some(&content));
        expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
        self.tools.append(&expander);
        ToolCard { args, result, file: None }
    }

    pub fn set_tool_result(&self, card: &ToolCard, result: &str) {
        card.result.set_text(result);
        if let Some((stats, _)) = &card.file {
            let (added, removed) = file_diff_stats(result);
            if added + removed > 0 { stats.set_text(&format!("+{added} −{removed}")); }
        }
    }
}
