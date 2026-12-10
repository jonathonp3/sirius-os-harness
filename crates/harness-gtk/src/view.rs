//! Reusable GTK chat renderer shared by the native harness apps.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use gtk4 as gtk;
use gtk::prelude::*;

struct InlineEntry {
    anchor: gtk::TextChildAnchor,
    widget: gtk::Widget,
}

#[derive(Clone)]
pub struct ChatPalette {
    pub role_fg: String,
    pub user_bg: String,
    pub agent_bg: String,
    pub heading_fg: String,
    pub code_fg: String,
    pub code_bg: String,
    pub inline_fg: String,
    pub inline_bg: String,
    pub link_fg: String,
}

impl Default for ChatPalette {
    fn default() -> Self {
        Self {
            role_fg: "#6b6b6b".into(), user_bg: "#EEF2F7".into(), agent_bg: "#F7F4EF".into(),
            heading_fg: "#1f1f1f".into(), code_fg: "#005cc5".into(), code_bg: "#f3f3f3".into(),
            inline_fg: "#1f6f95".into(), inline_bg: "#e8eef8".into(), link_fg: "#0969da".into(),
        }
    }
}

#[derive(Clone, Default)]
pub struct MessageActions {
    pub copy: Option<Rc<dyn Fn()>>,
    pub thumbs_up: Option<Rc<dyn Fn()>>,
    pub thumbs_down: Option<Rc<dyn Fn()>>,
    pub branch: Option<Rc<dyn Fn()>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkDetail {
    Compact,
    Standard,
    #[default]
    Detailed,
    Verbose,
}

impl WorkDetail {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "compact" => Some(Self::Compact),
            "standard" => Some(Self::Standard),
            "detailed" => Some(Self::Detailed),
            "verbose" => Some(Self::Verbose),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct ChatView {
    pub text: gtk::TextView,
    pub tools: gtk::Box,
    palette: ChatPalette,
    tool_entries: Rc<RefCell<VecDeque<InlineEntry>>>,
    work_detail: Rc<Cell<WorkDetail>>,
    work_expanders: Rc<RefCell<Vec<gtk::Expander>>>,
    scroll: Rc<RefCell<Option<gtk::ScrolledWindow>>>,
    follow_output: Rc<Cell<bool>>,
    auto_scrolling: Rc<Cell<bool>>,
    scroll_pending: Rc<Cell<bool>>,
    tools_in_response: Rc<Cell<bool>>,
}

pub struct ToolCard {
    pub args: gtk::Label,
    pub result: gtk::Label,
    file: Option<(gtk::Label, String)>,
}

/// Collapsed header for a reasoning row.
///
/// While streaming, show the most recent completed line so the reader can see
/// the model is making progress. Once settled, show the first line of the
/// finished trace. Markdown emphasis is stripped and the result is capped so
/// the header stays a single line, matching the Electron apps.
fn reasoning_label(text: &str, streaming: bool) -> String {
    let mut summary = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        summary = line.to_string();
        if streaming {
            // Keep scanning: the newest non-empty line wins while streaming.
            continue;
        }
        break;
    }
    let plain = summary.replace("**", "");
    let plain = plain.trim_start_matches(|c: char| matches!(c, '#' | '>' | '*' | '-' | ' ')).trim();
    if plain.is_empty() {
        return "Thinking".to_string();
    }
    let capped = if plain.chars().count() > 120 {
        let mut short: String = plain.chars().take(119).collect();
        short.push('…');
        short
    } else {
        plain.to_string()
    };
    format!("Thinking · {capped}")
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

/// What a single markdown line should become when styled in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MdLine {
    Fence,
    Code,
    H1,
    H2,
    H3,
    Quote,
    List,
    Plain,
}

/// Split one line into `(text, tags)` segments, stripping `**` and backticks.
///
/// Building the line from segments avoids deleting markers in place, which
/// shifts every later offset and is what used to truncate a line's tail.
fn inline_segments(text: &str, base: &[&'static str]) -> Vec<(String, Vec<&'static str>)> {
    let mut out: Vec<(String, Vec<&'static str>)> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let bold = rest.find("**");
        let code = rest.find('`');
        let (start, marker, tag) = match (bold, code) {
            (Some(b), Some(c)) if b < c => (b, 2, "md-bold"),
            (Some(_), Some(c)) => (c, 1, "md-inline-code"),
            (Some(b), None) => (b, 2, "md-bold"),
            (None, Some(c)) => (c, 1, "md-inline-code"),
            (None, None) => break,
        };
        let opener = if marker == 2 { "**" } else { "`" };
        let Some(close) = rest[start + marker..].find(opener) else { break };
        plain.push_str(&rest[..start]);
        if !plain.is_empty() {
            // `mem::take` on the tags emptied the vector before it was pushed,
            // so the text preceding a span lost the block's base tag. That is
            // why a heading only rendered as a heading when it contained no
            // bold or code span.
            out.push((std::mem::take(&mut plain), base.to_vec()));
        }
        let inner = &rest[start + marker..start + marker + close];
        let mut tags = base.to_vec();
        tags.push(tag);
        if tag == "md-bold" {
            // A bold span can contain inline code: `**`~/.local/...` is 104 GB**`.
            // Recurse so the backticks are stripped and the code is tagged.
            let mut nested = inline_segments(inner, &tags);
            if nested.is_empty() {
                out.push((inner.to_string(), tags));
            } else {
                out.append(&mut nested);
            }
        } else {
            out.push((inner.to_string(), tags));
        }
        rest = &rest[start + marker + close + marker..];
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push((plain, base.to_vec()));
    }
    out
}

/// Locate `**bold**` and `` `code` `` spans in one line.
///
/// Returns `(open, close, marker length, tag)`. The marker length is carried
/// explicitly because `**` occupies two characters and `` ` `` occupies one.
fn inline_spans(text: &str) -> Vec<(i32, i32, i32, &'static str)> {
    let mut spans = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if index + 1 < chars.len() && chars[index] == '*' && chars[index + 1] == '*' {
            if let Some(close) = (index + 2..chars.len().saturating_sub(1))
                .find(|&k| chars[k] == '*' && chars[k + 1] == '*')
            {
                spans.push((index as i32, close as i32, 2, "md-bold"));
                index = close + 2;
                continue;
            }
        }
        if chars[index] == '`' {
            if let Some(close) = (index + 1..chars.len()).find(|&k| chars[k] == '`') {
                spans.push((index as i32, close as i32, 1, "md-inline-code"));
                index = close + 1;
                continue;
            }
        }
        index += 1;
    }
    spans
}

/// Classify markdown lines, tracking fenced code blocks.
///
/// Kept separate from the GTK buffer work so it can be tested without a
/// display.
fn classify_markdown(lines: &[&str]) -> Vec<MdLine> {
    let mut kinds = Vec::with_capacity(lines.len());
    let mut in_code = false;
    for line in lines {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            kinds.push(MdLine::Fence);
            in_code = !in_code;
            continue;
        }
        if in_code {
            kinds.push(MdLine::Code);
            continue;
        }
        kinds.push(if trimmed.starts_with("### ") {
            MdLine::H3
        } else if trimmed.starts_with("## ") {
            MdLine::H2
        } else if trimmed.starts_with("# ") {
            MdLine::H1
        } else if trimmed.starts_with("> ") {
            MdLine::Quote
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            MdLine::List
        } else {
            MdLine::Plain
        });
    }
    kinds
}

impl ChatView {
    pub fn new() -> Self { Self::new_with_palette(ChatPalette::default()) }

    pub fn new_with_palette(palette: ChatPalette) -> Self {
        let text = gtk::TextView::new();
        text.set_editable(false);
        text.set_cursor_visible(false);
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let view = Self {
            text,
            tools,
            palette,
            tool_entries: Rc::new(RefCell::new(VecDeque::new())),
            work_detail: Rc::new(Cell::new(WorkDetail::Detailed)),
            work_expanders: Rc::new(RefCell::new(Vec::new())),
            scroll: Rc::new(RefCell::new(None)),
            follow_output: Rc::new(Cell::new(true)),
            auto_scrolling: Rc::new(Cell::new(false)),
            scroll_pending: Rc::new(Cell::new(false)),
            tools_in_response: Rc::new(Cell::new(false)),
        };
        view.ensure_tags();
        view
    }

    /// Attach the scrolled window that contains this view.
    ///
    /// New output follows the bottom while the user is at the bottom. Scrolling
    /// up pauses following; returning to the bottom resumes it.
    pub fn attach_scroll(&self, scroll: &gtk::ScrolledWindow) {
        *self.scroll.borrow_mut() = Some(scroll.clone());

        let follow = self.follow_output.clone();
        let auto = self.auto_scrolling.clone();
        scroll.vadjustment().connect_value_changed(move |adjustment| {
            if auto.get() {
                return;
            }
            let remaining = adjustment.upper() - adjustment.page_size() - adjustment.value();
            follow.set(remaining <= 32.0);
        });
    }

    /// Keep the newest output visible if the user has not scrolled away.
    pub fn scroll_to_bottom(&self) {
        if !self.follow_output.get() || self.scroll_pending.replace(true) {
            return;
        }
        let scroll = self.scroll.borrow().clone();
        let Some(scroll) = scroll else {
            self.scroll_pending.set(false);
            return;
        };

        let follow = self.follow_output.clone();
        let auto = self.auto_scrolling.clone();
        let pending = self.scroll_pending.clone();
        self.auto_scrolling.set(true);
        // A single deferred scroll runs before the text view has re-laid-out
        // after an insert, so `upper` is still the old height and the view
        // lands short of the bottom. Re-pin each frame until the height stops
        // growing, then release the pending flag.
        let last_upper = Rc::new(Cell::new(f64::NAN));
        let attempts = Rc::new(Cell::new(0u32));
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            if !follow.get() {
                auto.set(false);
                pending.set(false);
                return gtk::glib::ControlFlow::Break;
            }
            let adjustment = scroll.vadjustment();
            let upper = adjustment.upper();
            adjustment.set_value((upper - adjustment.page_size()).max(0.0));
            let attempt = attempts.get() + 1;
            attempts.set(attempt);
            let stable = (upper - last_upper.get()).abs() < 1.0;
            last_upper.set(upper);
            if (stable && attempt > 2) || attempt > 30 {
                auto.set(false);
                pending.set(false);
                gtk::glib::ControlFlow::Break
            } else {
                gtk::glib::ControlFlow::Continue
            }
        });
    }

    /// Scroll to the true bottom once the layout has settled.
    ///
    /// Restoring a session renders a whole transcript in one go. A single
    /// deferred scroll is unreliable: the text view has not finished
    /// allocating, so `upper` is still small and the view lands part-way up
    /// the transcript. This retries across several frames until the
    /// adjustment stops growing, then pins to `upper - page_size`.
    pub fn scroll_to_bottom_settled(&self) {
        let scroll = self.scroll.borrow().clone();
        let Some(scroll) = scroll else { return };
        let attempts = Rc::new(Cell::new(0u32));
        let last_upper = Rc::new(Cell::new(f64::NAN));
        let scroll_retry = scroll.clone();
        let attempts_retry = attempts.clone();
        let last_retry = last_upper.clone();
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            let adjustment = scroll_retry.vadjustment();
            let upper = adjustment.upper();
            let target = (upper - adjustment.page_size()).max(0.0);
            adjustment.set_value(target);
            let attempt = attempts_retry.get() + 1;
            attempts_retry.set(attempt);
            let stable = (upper - last_retry.get()).abs() < 1.0;
            last_retry.set(upper);
            // Stop once the height has been stable for two frames, or after
            // roughly half a second as a hard cap.
            if (stable && attempt > 2) || attempt > 30 {
                gtk::glib::ControlFlow::Break
            } else {
                gtk::glib::ControlFlow::Continue
            }
        });
    }

    pub fn apply_palette(&self, palette: ChatPalette) {
        self.ensure_tags();
        let buffer = self.text.buffer();
        let table = buffer.tag_table();
        let set = |name: &str, property: &str, value: &str| {
            if let Some(tag) = table.lookup(name) { tag.set_property(property, value); }
        };
        set("role", "foreground", &palette.role_fg);
        set("user-body", "paragraph-background", &palette.user_bg);
        set("assistant-body", "paragraph-background", &palette.agent_bg);
        for name in ["md-h1", "md-h2", "md-h3"] { set(name, "foreground", &palette.heading_fg); }
        set("md-code", "foreground", &palette.code_fg); set("md-code", "background", &palette.code_bg);
        set("md-inline-code", "foreground", &palette.inline_fg); set("md-inline-code", "background", &palette.inline_bg);
        set("md-link", "foreground", &palette.link_fg);
        set("md-quote", "foreground", &palette.role_fg);
    }

    fn ensure_tags(&self) {
        let buffer = self.text.buffer();
        if buffer.tag_table().lookup("role").is_some() {
            if buffer.tag_table().lookup("md-quote").is_none() {
                buffer.create_tag(Some("md-quote"), &[("foreground", &self.palette.role_fg.as_str()), ("style", &gtk::pango::Style::Italic)]);
            }
            if buffer.tag_table().lookup("md-list").is_none() {
                buffer.create_tag(Some("md-list"), &[("left-margin", &20i32)]);
            }
            return;
        }
        let p = &self.palette;
        buffer.create_tag(Some("role"), &[("weight", &700i32), ("foreground", &p.role_fg.as_str()), ("pixels-above-lines", &8i32)]);
        buffer.create_tag(Some("user-body"), &[("paragraph-background", &p.user_bg.as_str()), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        buffer.create_tag(Some("assistant-body"), &[("paragraph-background", &p.agent_bg.as_str()), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        buffer.create_tag(Some("md-h1"), &[("weight", &800i32), ("scale", &1.6f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &10i32)]);
        buffer.create_tag(Some("md-h2"), &[("weight", &700i32), ("scale", &1.35f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &8i32)]);
        buffer.create_tag(Some("md-h3"), &[("weight", &700i32), ("scale", &1.15f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &6i32)]);
        buffer.create_tag(Some("md-bold"), &[("weight", &700i32)]);
        buffer.create_tag(Some("md-code"), &[("family", &"monospace"), ("foreground", &p.code_fg.as_str()), ("background", &p.code_bg.as_str())]);
        buffer.create_tag(Some("md-inline-code"), &[("family", &"monospace"), ("foreground", &p.inline_fg.as_str()), ("background", &p.inline_bg.as_str())]);
        buffer.create_tag(Some("md-link"), &[("foreground", &p.link_fg.as_str()), ("underline", &gtk::pango::Underline::Single)]);
        buffer.create_tag(Some("md-quote"), &[("foreground", &p.role_fg.as_str()), ("style", &gtk::pango::Style::Italic)]);
        buffer.create_tag(Some("md-list"), &[("left-margin", &20i32)]);
    }

    pub fn tool_card_count(&self) -> usize { self.tool_entries.borrow().len() }

    pub fn clear(&self) {
        self.text.buffer().set_text("");
        while let Some(child) = self.tools.first_child() { self.tools.remove(&child); }
        self.tool_entries.borrow_mut().clear();
        self.tools_in_response.set(false);
        self.follow_output.set(true);
    }

    /// Resume following new output.
    ///
    /// Sending a prompt is an explicit request to see the answer, so following
    /// resumes even if the user had scrolled up to read history.
    pub fn resume_following(&self) {
        self.follow_output.set(true);
    }

    /// Whether a tool card has been placed inside the current response.
    ///
    /// Exposed so the render example can assert that finishing a response
    /// styles the text in place instead of rebuilding it.
    pub fn tools_in_response(&self) -> bool {
        self.tools_in_response.get()
    }

    pub fn append_role(&self, role: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut end = buffer.end_iter();
        buffer.insert_with_tags_by_name(&mut end, &format!("\n{role}\n"), &["role"]);
        self.scroll_to_bottom();
    }

    pub fn append_text(&self, text: &str) {
        let mut end = self.text.buffer().end_iter();
        self.text.buffer().insert(&mut end, text);
        self.scroll_to_bottom();
    }

    pub fn append_user(&self, text: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut end = buffer.end_iter();
        buffer.insert_with_tags_by_name(&mut end, text, &["user-body"]);
        buffer.insert(&mut end, "\n");
        self.scroll_to_bottom();
    }

    pub fn begin_assistant(&self) -> gtk::TextMark {
        self.tools_in_response.set(false);
        self.text.buffer().create_mark(None, &self.text.buffer().end_iter(), true)
    }

    pub fn append_markdown(&self, text: &str) {
        // Models frequently begin with several blank lines; rendering them
        // after the role label creates a large empty gap above the answer.
        let text = text.trim_start_matches(|character| character == '\n' || character == '\r');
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
                else if let Some(value) = trimmed.strip_prefix("> ") { (Some("md-quote"), value) }
                else if let Some(value) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) { (Some("md-list"), value) }
                else { (None, line) };
            let leading = &line[..line.len() - trimmed.len()];
            if let Some(tag) = tag {
                // Keep the indentation the author wrote; it used to be dropped
                // for headings, quotes, and list items.
                if !leading.is_empty() {
                    let mut iter = buffer.end_iter();
                    buffer.insert(&mut iter, leading);
                }
                if tag == "md-list" {
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, "• ", &[tag]);
                }
                // Build the content from segments so bold and inline code
                // inside a heading, quote, or bullet are styled rather than
                // inserted with their markers intact.
                for (text, tags) in inline_segments(content, &[tag]) {
                    if text.is_empty() { continue; }
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, &text, &tags);
                }
                let mut end = buffer.end_iter();
                buffer.insert(&mut end, "\n");
            } else {
                self.append_inline(content);
                let mut end = buffer.end_iter();
                buffer.insert(&mut end, "\n");
            }
        }
        self.scroll_to_bottom();
    }

    fn append_inline(&self, text: &str) {
        // One implementation for both paths, so a span nested inside another
        // behaves the same whether the text is streamed or styled in place.
        let buffer = self.text.buffer();
        for (segment, tags) in inline_segments(text, &[]) {
            if segment.is_empty() { continue; }
            let mut iter = buffer.end_iter();
            if tags.is_empty() {
                buffer.insert(&mut iter, &segment);
            } else {
                buffer.insert_with_tags_by_name(&mut iter, &segment, &tags);
            }
        }
    }

    pub fn finish_assistant(&self, mark: &gtk::TextMark) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut start = buffer.iter_at_mark(mark);
        let mut end = buffer.end_iter();
        if self.tools_in_response.get() {
            // Same reasoning as `finish_assistant_with`: style in place so the
            // tool cards inside this range are not destroyed.
            let start_offset = start.offset();
            let end_offset = end.offset();
            self.style_markdown_region(start_offset, end_offset);
            let body_start = buffer.iter_at_mark(mark);
            let body_end = buffer.end_iter();
            buffer.apply_tag_by_name("assistant-body", &body_start, &body_end);
            buffer.delete_mark(mark);
            self.scroll_to_bottom();
            return;
        }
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
        self.scroll_to_bottom();
    }

    /// Finish a streamed response without reading it back out of the GTK
    /// buffer. GTK can crash in `gtk_text_btree_get_text` while a large
    /// response is still attached to a live mark, so callers that already
    /// accumulated the streamed text should use this instead.
    pub fn finish_assistant_with(&self, mark: &gtk::TextMark, text: &str) {
        let buffer = self.text.buffer();
        self.ensure_tags();
        let mut start = buffer.iter_at_mark(mark);
        let mut end = buffer.end_iter();
        if self.tools_in_response.get() {
            let body = buffer.text(&start, &end, false);
            if body.trim().is_empty() {
                self.append_markdown(text);
            } else {
                // Style the streamed text where it sits. Deleting and
                // re-rendering would drop the tool cards, which are child
                // anchors inside this same range.
                let start_offset = start.offset();
                let end_offset = end.offset();
                self.style_markdown_region(start_offset, end_offset);
            }
            let body_start = buffer.iter_at_mark(mark);
            let body_end = buffer.end_iter();
            buffer.apply_tag_by_name("assistant-body", &body_start, &body_end);
            buffer.delete_mark(mark);
            self.scroll_to_bottom();
            return;
        }
        if start < end {
            buffer.delete(&mut start, &mut end);
            self.append_markdown(text);
            let body_start = buffer.iter_at_mark(mark);
            let body_end = buffer.end_iter();
            buffer.apply_tag_by_name("assistant-body", &body_start, &body_end);
        }
        buffer.delete_mark(mark);
        self.scroll_to_bottom();
    }

    /// Apply markdown styling to text that is already in the buffer.
    ///
    /// `finish_assistant_with` cannot simply delete the streamed text and
    /// re-render it: tool cards live in the same buffer as child anchors, and
    /// deleting their range destroys the widgets. Styling in place leaves the
    /// anchors untouched, so the live view ends up looking like the reloaded
    /// one. Edits run back to front so earlier offsets stay valid.
    fn style_markdown_region(&self, start_offset: i32, end_offset: i32) {
        if end_offset <= start_offset { return; }
        let buffer = self.text.buffer();
        let region = buffer.text(&buffer.iter_at_offset(start_offset), &buffer.iter_at_offset(end_offset), false).to_string();
        if region.is_empty() { return; }

        // A tool card is a child anchor: it occupies one character in the
        // buffer (U+FFFC) but is absent from the extracted text, so
        // accumulating text lengths drifts by one per anchor and every later
        // line is styled against the wrong range. Walk the buffer instead and
        // mark anchor lines so they can be skipped.
        let mut lines: Vec<(i32, String)> = Vec::new();
        let mut line_start = start_offset;
        loop {
            let mut text = String::new();
            let mut probe = buffer.iter_at_offset(line_start);
            while probe.offset() < end_offset && probe.char() != '\n' {
                if probe.child_anchor().is_some() {
                    text.push('\u{fffc}');
                } else {
                    text.push(probe.char());
                }
                if !probe.forward_char() { break; }
            }
            lines.push((line_start, text));
            if probe.offset() >= end_offset { break; }
            if !probe.forward_char() { break; }
            line_start = probe.offset();
        }

        let raw: Vec<&str> = lines.iter().map(|(_, line)| line.as_str()).collect();
        let kinds = classify_markdown(&raw);

        // Rewrite one line at a time, last line first, so the offsets of the
        // lines still to be handled never move. Each line is rebuilt from
        // segments rather than having its markers deleted in place: deleting
        // shifts every later offset, which is what truncated the tail of a
        // line and left backticks behind inside a bold span.
        for index in (0..lines.len()).rev() {
            let (line_offset, line) = &lines[index];
            // `line_offset` is already absolute (it came from the buffer),
            // so adding `start_offset` again shifted every line.
            let line_start = *line_offset;
            let chars = line.chars().count() as i32;
            // `chars` counts the anchor placeholder too, which matches the
            // buffer width of the line.
            let trimmed = line.trim_start();
            let leading = (line.chars().count() - trimmed.chars().count()) as i32;

            // Leave anchor lines alone: they hold the tool card widgets.
            if line.contains('\u{fffc}') {
                continue;
            }
            if kinds[index] == MdLine::Fence {
                let mut a = buffer.iter_at_offset(line_start);
                let mut b = buffer.iter_at_offset((line_start + chars + 1).min(end_offset));
                buffer.delete(&mut a, &mut b);
                continue;
            }

            let (content_start, segments) = match kinds[index] {
                MdLine::Code => (line_start, vec![(line.clone(), vec!["md-code"])]),
                MdLine::H1 => (line_start + leading, inline_segments(trimmed.strip_prefix("# ").unwrap_or(trimmed), &["md-h1"])),
                MdLine::H2 => (line_start + leading, inline_segments(trimmed.strip_prefix("## ").unwrap_or(trimmed), &["md-h2"])),
                MdLine::H3 => (line_start + leading, inline_segments(trimmed.strip_prefix("### ").unwrap_or(trimmed), &["md-h3"])),
                MdLine::Quote => (line_start + leading, inline_segments(trimmed.strip_prefix("> ").unwrap_or(trimmed), &["md-quote"])),
                MdLine::List => {
                    let rest = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")).unwrap_or(trimmed);
                    let mut segs = vec![("\u{2022} ".to_string(), vec!["md-list"])];
                    segs.extend(inline_segments(rest, &["md-list"]));
                    (line_start + leading, segs)
                }
                MdLine::Plain | MdLine::Fence => (line_start, inline_segments(line, &[])),
            };

            // Indentation is kept as an untagged prefix for block lines.
            let mut all: Vec<(String, Vec<&'static str>)> = Vec::new();
            if content_start > line_start {
                all.push((line[..leading as usize].to_string(), Vec::new()));
            }
            all.extend(segments);

            let content_end = line_start + chars;
            if content_end > content_start {
                let mut a = buffer.iter_at_offset(content_start);
                let mut b = buffer.iter_at_offset(content_end);
                buffer.delete(&mut a, &mut b);
            }
            let mut iter = buffer.iter_at_offset(content_start);
            for (text, tags) in all {
                if text.is_empty() { continue; }
                if tags.is_empty() {
                    buffer.insert(&mut iter, &text);
                } else {
                    buffer.insert_with_tags_by_name(&mut iter, &text, &tags);
                }
            }
        }
    }

    fn insert_inline(&self, widget: &impl IsA<gtk::Widget>) -> gtk::TextChildAnchor {
        let buffer = self.text.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        if !text.ends_with('\n') {
            let mut end = buffer.end_iter();
            buffer.insert(&mut end, "\n");
        }
        let mut end = buffer.end_iter();
        let anchor = buffer.create_child_anchor(&mut end);
        self.text.add_child_at_anchor(widget, &anchor);
        let mut end = buffer.end_iter();
        buffer.insert(&mut end, "\n");
        anchor
    }

    fn trim_tools(&self) {
        loop {
            let entry = {
                let entries = self.tool_entries.borrow();
                if entries.len() <= 4 { return; }
                entries.front().map(|entry| InlineEntry { anchor: entry.anchor.clone(), widget: entry.widget.clone() })
            };
            let Some(entry) = entry else { return; };
            self.tool_entries.borrow_mut().pop_front();
            entry.widget.set_visible(false);
        }
    }

    fn track_tool(&self, anchor: gtk::TextChildAnchor, widget: gtk::Widget) {
        self.tools_in_response.set(true);
        self.tool_entries.borrow_mut().push_back(InlineEntry { anchor, widget });
        self.trim_tools();
    }

    pub fn add_tool_output(&self, label: &str, text: &str) {
        let content = gtk::Label::new(Some(text));
        content.set_xalign(0.0); content.set_wrap(true); content.set_selectable(true);
        let expander = gtk::Expander::new(Some(label)); expander.set_child(Some(&content));
        expander.add_css_class("tool-card");
        expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
        let anchor = self.insert_inline(&expander);
        self.track_tool(anchor, expander.upcast());
        self.scroll_to_bottom();
    }

    pub fn set_work_detail(&self, detail: WorkDetail) {
        self.work_detail.set(detail);
    }

    pub fn collapse_work(&self) {
        for expander in self.work_expanders.borrow().iter() {
            expander.set_expanded(false);
        }
    }

    pub fn add_reasoning(&self, text: &str) -> (gtk::Expander, gtk::Label) {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
        let detail = self.work_detail.get();
        let expander = gtk::Expander::new(Some(&reasoning_label(text, true)));
        expander.set_visible(detail != WorkDetail::Compact);
        expander.set_expanded(matches!(detail, WorkDetail::Detailed | WorkDetail::Verbose));
        expander.set_child(Some(&label));
        self.work_expanders.borrow_mut().push(expander.clone());
        self.insert_inline(&expander);
        let view = self.clone();
        let expander_live = expander.clone();
        // Keep the collapsed header in step with the streaming trace so the
        // summary always reflects the latest completed line.
        label.connect_notify_local(Some("label"), move |label, _| {
            if !expander_live.is_expanded() {
                expander_live.set_label(Some(&reasoning_label(&label.text(), true)));
            }
            view.scroll_to_bottom();
        });
        self.scroll_to_bottom();
        (expander, label)
    }

    /// Settle a finished reasoning row: collapse it and show the summary of the
    /// complete trace instead of the streaming preview.
    pub fn finish_reasoning(&self, expander: &gtk::Expander, label: &gtk::Label) {
        expander.set_label(Some(&reasoning_label(&label.text(), false)));
        expander.set_expanded(false);
        expander.add_css_class("analysis-complete");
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
                let detail = self.work_detail.get();
                let details = gtk::Expander::new(Some("Details"));
                let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 4); detail_box.append(&args); detail_box.append(&result);
                details.set_child(Some(&detail_box));
                details.set_expanded(matches!(detail, WorkDetail::Detailed | WorkDetail::Verbose));
                self.work_expanders.borrow_mut().push(details.clone());
                let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                body.set_margin_top(8); body.set_margin_bottom(8); body.set_margin_start(10); body.set_margin_end(10);
                body.append(&header); body.append(&details);
                let frame = gtk::Frame::new(None); frame.add_css_class("file-card"); frame.set_child(Some(&body));
                frame.set_margin_start(12); frame.set_margin_end(12); frame.set_margin_bottom(4);
                frame.set_visible(detail != WorkDetail::Compact);
                let anchor = self.insert_inline(&frame);
                self.track_tool(anchor, frame.upcast());
                self.scroll_to_bottom();
                return ToolCard { args, result, file: Some((stats, path)) };
            }
        }
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.append(&args); content.append(&result);
        let detail = self.work_detail.get();
        let expander = gtk::Expander::new(Some(&format!("Tool: {name}"))); expander.set_child(Some(&content));
        expander.set_visible(detail != WorkDetail::Compact);
        expander.set_expanded(matches!(detail, WorkDetail::Detailed | WorkDetail::Verbose));
        expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
        self.work_expanders.borrow_mut().push(expander.clone());
        let anchor = self.insert_inline(&expander);
        self.track_tool(anchor, expander.upcast());
        self.scroll_to_bottom();
        ToolCard { args, result, file: None }
    }

    pub fn set_tool_result(&self, card: &ToolCard, result: &str) {
        card.result.set_text(result);
        if let Some((stats, _)) = &card.file {
            let (added, removed) = file_diff_stats(result);
            if added + removed > 0 { stats.set_text(&format!("+{added} −{removed}")); }
        }
        self.scroll_to_bottom();
    }

    pub fn add_actions(&self, actions: &MessageActions) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_margin_start(16); row.set_margin_end(16); row.set_margin_top(2); row.set_margin_bottom(8);
        if let Some(callback) = &actions.copy {
            let button = gtk::Button::from_icon_name("edit-copy-symbolic");
            button.add_css_class("flat"); button.set_tooltip_text(Some("Copy response"));
            let callback = callback.clone();
            button.connect_clicked(move |_| callback());
            row.append(&button);
        }
        for (label, tooltip, callback) in [("👍", "Good response", &actions.thumbs_up), ("👎", "Bad response", &actions.thumbs_down)] {
            if let Some(callback) = callback {
                let button = gtk::Button::with_label(label);
                button.add_css_class("flat"); button.set_tooltip_text(Some(tooltip));
                let callback = callback.clone();
                button.connect_clicked(move |_| callback());
                row.append(&button);
            }
        }
        if let Some(callback) = &actions.branch {
            let button = gtk::Button::with_label("Branch");
            button.add_css_class("flat"); button.set_tooltip_text(Some("Branch from this response"));
            let callback = callback.clone();
            button.connect_clicked(move |_| callback());
            row.append(&button);
        }
        if row.first_child().is_none() { return; }
        let buffer = self.text.buffer();
        let mut end = buffer.end_iter();
        buffer.insert(&mut end, "\n");
        let line = buffer.line_count().saturating_sub(1);
        if let Some(line_start) = buffer.iter_at_line(line) {
            let line_end = buffer.end_iter();
            for tag in ["assistant-body", "md-code", "md-inline-code", "md-quote", "md-list"] {
                buffer.remove_tag_by_name(tag, &line_start, &line_end);
            }
        }
        let mut end = buffer.end_iter();
        let anchor = buffer.create_child_anchor(&mut end);
        self.text.add_child_at_anchor(&row, &anchor);
        self.scroll_to_bottom();
    }
}

#[cfg(test)]
mod tests {
    use super::{classify_markdown, inline_segments, inline_spans, MdLine};

    #[test]
    fn classifies_headings_lists_and_quotes() {
        let kinds = classify_markdown(&["# One", "## Two", "### Three", "- item", "* item", "> quote", "plain"]);
        assert_eq!(kinds, vec![MdLine::H1, MdLine::H2, MdLine::H3, MdLine::List, MdLine::List, MdLine::Quote, MdLine::Plain]);
    }

    #[test]
    fn fenced_code_is_not_treated_as_markdown() {
        let kinds = classify_markdown(&["```", "# not a heading", "- not a list", "```", "# heading again"]);
        assert_eq!(kinds, vec![MdLine::Fence, MdLine::Code, MdLine::Code, MdLine::Fence, MdLine::H1]);
    }

    #[test]
    fn indented_markers_still_count() {
        let kinds = classify_markdown(&["   ## Indented", "    - nested"]);
        assert_eq!(kinds, vec![MdLine::H2, MdLine::List]);
    }

    #[test]
    fn list_marker_is_two_chars_wide() {
        // "- " and "* " are both two characters, so the bullet replaces the
        // marker without shifting the rest of the line.
        for marker in ["- item", "* item"] {
            assert_eq!(classify_markdown(&[marker]), vec![MdLine::List]);
        }
    }

    #[test]
    fn inline_spans_are_found_in_plain_text() {
        let spans = inline_spans("a **bold** and `code` here");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].2, 2, "bold markers are two characters wide");
        assert_eq!(spans[1].2, 1, "inline code markers are one character wide");
    }

    #[test]
    fn spans_are_ordered_by_whichever_opens_first() {
        // A code span before a bold span used to be emitted verbatim, because
        // the scanner always looked for `**` first.
        let spans = inline_spans("Use `x` and **y** here.");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].3, "md-inline-code");
        assert_eq!(spans[1].3, "md-bold");
        assert!(spans[0].0 < spans[1].0, "spans must be in source order");
    }

    #[test]
    fn unclosed_markers_are_left_alone() {
        assert!(inline_spans("an **unclosed span").is_empty());
        assert!(inline_spans("an `unclosed span").is_empty());
    }

    #[test]
    fn segments_strip_all_markers() {
        let segs = inline_segments("a **bold** and `code` here", &[]);
        let joined: String = segs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "a bold and code here");
        assert!(!joined.contains('*') && !joined.contains('`'));
    }

    #[test]
    fn code_inside_bold_is_styled_and_unwrapped() {
        // `**`~/.local/share/llama.cpp/models` is 104 GB**`
        let segs = inline_segments("**`path` is 104 GB**", &[]);
        let joined: String = segs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "path is 104 GB");
        assert!(!joined.contains('`'));
        let code = segs.iter().find(|(t, _)| t == "path").expect("code segment");
        assert!(code.1.contains(&"md-inline-code"));
        assert!(code.1.contains(&"md-bold"));
    }

    #[test]
    fn segments_preserve_every_character_of_plain_text() {
        let input = "plain text with no markers at all";
        let segs = inline_segments(input, &[]);
        let joined: String = segs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, input);
    }

    #[test]
    fn text_before_a_span_keeps_the_block_tag() {
        // `mem::take` on the tag vector emptied it before the push, so the
        // text preceding a bold span lost the heading tag and rendered as
        // plain body text.
        let segs = inline_segments("Not suitable — cannot fit", &["md-h2"]);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].0, "Not suitable — cannot fit");
        assert_eq!(segs[0].1, vec!["md-h2"]);
    }

    #[test]
    fn heading_with_a_span_keeps_the_tag_on_both_parts() {
        let segs = inline_segments("One **difference** here", &["md-h2"]);
        assert_eq!(segs.len(), 3);
        for (_, tags) in &segs {
            assert!(tags.contains(&"md-h2"), "every segment keeps the block tag");
        }
        assert!(segs[1].1.contains(&"md-bold"));
    }

    #[test]
    fn hashes_without_space_are_plain_text() {
        let kinds = classify_markdown(&["#hashtag", "-dash", ">quote"]);
        assert_eq!(kinds, vec![MdLine::Plain, MdLine::Plain, MdLine::Plain]);
    }
}
