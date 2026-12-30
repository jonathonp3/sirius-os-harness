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
    /// Foreground for the user's message; `None` preserves the transcript
    /// foreground from the app CSS.
    pub user_fg: Option<String>,
    pub list_marker_fg: Option<String>,
    pub user_bg: String,
    pub agent_bg: String,
    pub heading_fg: String,
    /// Colour for `**bold**`. Defaults to the heading colour so a bold span
    /// reads as emphasis rather than as body text with extra weight.
    pub bold_fg: String,
    pub code_fg: String,
    pub code_bg: String,
    /// `Some(dark)` enables Builder syntax token colors for fenced code.
    pub syntax_dark: Option<bool>,
    pub code_comment_fg: Option<String>,
    pub bold_number_fg: Option<String>,
    pub inline_fg: String,
    pub inline_bg: String,
    pub link_fg: String,
}

impl Default for ChatPalette {
    fn default() -> Self {
        Self {
            role_fg: "#6b6b6b".into(), user_fg: None, list_marker_fg: None, user_bg: "#EEF2F7".into(), agent_bg: "#F7F4EF".into(),
            heading_fg: "#1f1f1f".into(), bold_fg: "#1f1f1f".into(), code_fg: "#005cc5".into(), code_bg: "#f3f3f3".into(), syntax_dark: None,
            code_comment_fg: None, bold_number_fg: None,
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
    show_tool_calls: Rc<Cell<bool>>,
    work_detail: Rc<Cell<WorkDetail>>,
    work_expanders: Rc<RefCell<Vec<gtk::Expander>>>,
    scroll: Rc<RefCell<Option<gtk::ScrolledWindow>>>,
    follow_output: Rc<Cell<bool>>,
    auto_scrolling: Rc<Cell<bool>>,
    scroll_pending: Rc<Cell<bool>>,
    tools_in_response: Rc<Cell<bool>>,
    /// Buffer ranges that hold a file path, so a click can open it.
    path_ranges: Rc<RefCell<Vec<(i32, i32, String)>>>,
}

pub struct ToolCard {
    pub args: gtk::Label,
    pub result: gtk::Label,
    file: Option<(gtk::Label, String)>,
}

/// Expand a leading `~/` to the home directory.
fn expand_home(path: &str) -> std::path::PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => std::path::PathBuf::from(home).join(rest),
            None => std::path::PathBuf::from(path),
        },
        None => std::path::PathBuf::from(path),
    }
}

/// Show a context menu for a path, anchored to `widget`.
fn show_path_menu(widget: &impl IsA<gtk::Widget>, path: &str, x: f64, y: f64) {
    let popover = gtk::Popover::new();
    popover.set_parent(widget);
    popover.set_has_arrow(false);
    popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    list.set_margin_top(6); list.set_margin_bottom(6); list.set_margin_start(6); list.set_margin_end(6);

    let open = gtk::Button::with_label("Open");
    let open_path = path.to_string();
    let popen = popover.clone();
    open.connect_clicked(move |_| { open_with_desktop(&open_path); popen.popdown(); });

    let reveal = gtk::Button::with_label("Show in file manager");
    let reveal_path = path.to_string();
    let preveal = popover.clone();
    reveal.connect_clicked(move |_| {
        if let Some(dir) = std::path::Path::new(&expand_home(&reveal_path)).parent() {
            let _ = std::process::Command::new("gio").arg("open").arg(dir).spawn();
        }
        preveal.popdown();
    });

    let copy = gtk::Button::with_label("Copy path");
    let copy_path = path.to_string();
    let pcopy = popover.clone();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&copy_path); }
        pcopy.popdown();
    });

    for button in [&open, &reveal, &copy] {
        button.add_css_class("flat");
        button.set_halign(gtk::Align::Fill);
        list.append(button);
    }
    popover.set_child(Some(&list));
    popover.popup();
}

/// Hand a path to the desktop's default application.
fn open_with_desktop(path: &str) {
    let _ = std::process::Command::new("gio").arg("open").arg(expand_home(path)).spawn();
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

/// Return the colored marker and the remaining content for a Markdown list
/// item. Ordered markers stay as written ("2. "); unordered markers become
/// the app's bullet.
fn list_marker(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return Some(("\u{2022} ".to_string(), rest));
    }
    let digits = line.chars().take_while(|character| character.is_ascii_digit()).count();
    if digits == 0 { return None; }
    let rest = &line[digits..];
    let content = rest.strip_prefix(". ")?;
    Some((line[..digits + 2].to_string(), content))
}

const CODE_TOKEN_TAGS: [(&str, fn(&crate::theme::CodePalette) -> &'static str); 7] = [
    ("md-code-comment", |palette| palette.comment),
    ("md-code-string", |palette| palette.string),
    ("md-code-keyword", |palette| palette.keyword),
    ("md-code-function", |palette| palette.function),
    ("md-code-constant", |palette| palette.constant),
    ("md-code-operator", |palette| palette.operator),
    ("md-code-variable", |palette| palette.variable),
];

fn code_tag_colors(palette: &ChatPalette) -> Vec<(&'static str, String)> {
    let syntax = palette.syntax_dark.map(crate::theme::builder_syntax);
    let comment = palette.code_comment_fg.clone()
        .or_else(|| syntax.as_ref().map(|syntax| syntax.comment.to_string()))
        .unwrap_or_else(|| palette.code_fg.clone());
    CODE_TOKEN_TAGS
        .iter()
        .map(|(name, pick)| {
            let color = if *name == "md-code-comment" {
                comment.clone()
            } else {
                syntax.as_ref().map(pick).unwrap_or(palette.code_fg.as_str()).to_string()
            };
            (*name, color)
        })
        .collect()
}

/// Split one line into `(text, tags)` segments, stripping `**` and backticks.
///
/// Building the line from segments avoids deleting markers in place, which
/// shifts every later offset and is what used to truncate a line's tail.
fn numbered_prefix(text: &str) -> Option<usize> {
    let digits = text.bytes().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 { return None; }
    text[digits..].strip_prefix(". ").map(|_| digits + 2)
}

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
            if let Some(prefix) = numbered_prefix(inner) {
                let (number, rest) = inner.split_at(prefix);
                let mut number_tags = tags.clone();
                number_tags.push("md-number-marker");
                out.push((number.to_string(), number_tags));
                let mut nested = inline_segments(rest, &tags);
                if nested.is_empty() {
                    if !rest.is_empty() {
                        out.push((rest.to_string(), tags));
                    }
                } else {
                    out.append(&mut nested);
                }
            } else {
                let mut nested = inline_segments(inner, &tags);
                if nested.is_empty() {
                    out.push((inner.to_string(), tags));
                } else {
                    out.append(&mut nested);
                }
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

/// Whether a path overlaps the contents of a `**bold**` or `` `code` `` span.
///
/// Text inside a span must stay as text so the span's markers are not split
/// across a child path widget.
fn path_overlaps_inline_span(text: &str, offset: usize, length: usize) -> bool {
    let from = offset as i32;
    let to = from + length as i32;
    inline_spans(text).iter().any(|(open, close, marker, _)| {
        let inner_start = open + marker;
        from < *close && to > inner_start
    })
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
        } else if list_marker(trimmed).is_some() {
            MdLine::List
        } else {
            MdLine::Plain
        });
    }
    kinds
}

/// Return the canonical language for every Markdown line, or `None` for prose
/// and fence lines. This keeps fence state in one place for both the initial
/// render and the in-place streaming restyle.
fn code_block_languages(lines: &[&str]) -> Vec<Option<&'static str>> {
    let mut languages = Vec::with_capacity(lines.len());
    let mut in_code = false;
    let mut language = None;
    for line in lines {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                in_code = false;
                language = None;
            } else {
                in_code = true;
                let info = trimmed.trim_start_matches('`').trim();
                language = crate::code::canonical_language(info);
            }
            languages.push(None);
            continue;
        }
        languages.push(if in_code { language } else { None });
    }
    languages
}

fn shell_keyword(word: &str) -> bool {
    matches!(
        word,
        "if" | "then" | "else" | "elif" | "fi" | "for" | "while" | "until" | "do" | "done"
            | "case" | "esac" | "select" | "function" | "in" | "time" | "coproc"
    )
}

fn shell_wrapper(word: &str) -> bool {
    matches!(word, "sudo" | "doas" | "env" | "command" | "exec" | "nohup" | "xargs")
}

fn shell_operator(chars: &[char], index: usize) -> Option<(String, usize)> {
    let current = chars[index];
    let next = chars.get(index + 1).copied();
    let operator = |text: &str, length: usize| Some((text.to_string(), index + length));
    match current {
        '|' if next == Some('|') => operator("||", 2),
        '|' if next == Some('&') => operator("|&", 2),
        '|' => operator("|", 1),
        '&' if next == Some('&') => operator("&&", 2),
        '&' if next == Some('>') => operator("&>", 2),
        '&' => operator("&", 1),
        ';' if next == Some(';') => operator(";;", 2),
        ';' => operator(";", 1),
        '>' if next == Some('>') => operator(">>", 2),
        '>' if next == Some('&') => operator(">&", 2),
        '>' if next == Some('|') => operator(">|", 2),
        '>' => operator(">", 1),
        '<' if next == Some('<') => operator("<<", 2),
        '<' if next == Some('&') => operator("<&", 2),
        '<' if next == Some('>') => operator("<>", 2),
        '<' => operator("<", 1),
        '[' if next == Some('[') => operator("[[", 2),
        ']' if next == Some(']') => operator("]]", 2),
        '[' => operator("[", 1),
        ']' => operator("]", 1),
        '(' | ')' | '{' | '}' | '=' | '!' => operator(&current.to_string(), 1),
        _ => None,
    }
}

fn push_shell_segment(
    segments: &mut Vec<(String, Option<&'static str>)>,
    text: String,
    tag: Option<&'static str>,
) {
    if text.is_empty() {
        return;
    }
    if let Some((last, last_tag)) = segments.last_mut() {
        if *last_tag == tag {
            last.push_str(&text);
            return;
        }
    }
    segments.push((text, tag));
}

/// A small shell tokenizer for chat code blocks. GtkSourceView's grammar
/// does not expose token ranges, so we use this for transcript spans while
/// the composer uses the full grammar and Builder scheme.
fn shell_code_tokens(line: &str) -> Vec<(String, Option<&'static str>)> {
    let chars: Vec<char> = line.chars().collect();
    let mut segments = Vec::new();
    let mut index = 0;
    let mut expect_command = true;
    while index < chars.len() {
        let current = chars[index];
        if current == '#'
            && (index == 0
                || matches!(
                    chars[index - 1],
                    ' ' | '\t' | ';' | '|' | '&' | '(' | ')' | '{' | '}' | '<' | '>'
                ))
        {
            push_shell_segment(
                &mut segments,
                chars[index..].iter().collect(),
                Some("md-code-comment"),
            );
            break;
        }
        if current == '\'' || current == '"' {
            let quote = current;
            let start = index;
            index += 1;
            while index < chars.len() {
                if quote == '"' && chars[index] == '\\' {
                    index = (index + 2).min(chars.len());
                    continue;
                }
                if chars[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            push_shell_segment(
                &mut segments,
                chars[start..index].iter().collect(),
                Some("md-code-string"),
            );
            expect_command = false;
            continue;
        }
        if current == '$' {
            let start = index;
            index += 1;
            if index < chars.len() && chars[index] == '{' {
                let mut depth = 1;
                index += 1;
                while index < chars.len() {
                    if chars[index] == '{' {
                        depth += 1;
                    } else if chars[index] == '}' {
                        depth -= 1;
                        if depth == 0 {
                            index += 1;
                            break;
                        }
                    }
                    index += 1;
                }
            } else if index < chars.len()
                && (chars[index].is_ascii_alphanumeric() || chars[index] == '_')
            {
                while index < chars.len()
                    && (chars[index].is_ascii_alphanumeric() || chars[index] == '_')
                {
                    index += 1;
                }
            } else if index < chars.len()
                && matches!(chars[index], '?' | '#' | '@' | '*' | '$' | '!' | '-' | '0'..='9')
            {
                index += 1;
            }
            if index == start + 1 {
                push_shell_segment(&mut segments, "$".to_string(), None);
            } else {
                push_shell_segment(
                    &mut segments,
                    chars[start..index].iter().collect(),
                    Some("md-code-variable"),
                );
            }
            expect_command = false;
            continue;
        }
        if current.is_ascii_digit() {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric()
                    || chars[index] == '.'
                    || chars[index] == '_')
            {
                index += 1;
            }
            push_shell_segment(
                &mut segments,
                chars[start..index].iter().collect(),
                Some("md-code-constant"),
            );
            expect_command = false;
            continue;
        }
        if !current.is_whitespace()
            && !matches!(
                current,
                '\'' | '"' | '#' | '$' | '|' | '&' | ';' | '<' | '>' | '(' | ')' | '{' | '}'
                    | '[' | ']' | '=' | '!'
            )
        {
            let start = index;
            while index < chars.len() {
                let next = chars[index];
                if next.is_whitespace()
                    || matches!(
                        next,
                        '\'' | '"' | '#' | '$' | '|' | '&' | ';' | '<' | '>' | '(' | ')'
                            | '{' | '}' | '[' | ']' | '=' | '!'
                    )
                {
                    break;
                }
                index += 1;
            }
            let word: String = chars[start..index].iter().collect();
            if chars.get(index) == Some(&'=') {
                push_shell_segment(&mut segments, word, Some("md-code-variable"));
                expect_command = false;
                continue;
            }
            if shell_keyword(&word) {
                push_shell_segment(&mut segments, word.clone(), Some("md-code-keyword"));
                expect_command = !matches!(word.as_str(), "for" | "case" | "select" | "in")
                    && !matches!(word.as_str(), "fi" | "done" | "esac");
                continue;
            }
            if expect_command {
                push_shell_segment(&mut segments, word.clone(), Some("md-code-function"));
                expect_command = shell_wrapper(&word);
            } else {
                push_shell_segment(&mut segments, word, None);
            }
            continue;
        }
        if let Some((operator, next)) = shell_operator(&chars, index) {
            push_shell_segment(&mut segments, operator.clone(), Some("md-code-operator"));
            if matches!(operator.as_str(), "|" | "||" | "&&" | ";" | ";;" | "|&" | "&" | "(") {
                expect_command = true;
            } else if matches!(operator.as_str(), "[[" | "[" | "]]" | "]" | ")" | "}") {
                expect_command = false;
            }
            index = next;
            continue;
        }
        push_shell_segment(&mut segments, current.to_string(), None);
        index += 1;
    }
    segments
}

fn code_segments(line: &str, language: Option<&str>) -> Vec<(String, Vec<&'static str>)> {
    let raw = if language == Some("sh") {
        shell_code_tokens(line)
    } else {
        vec![(line.to_string(), None)]
    };
    raw.into_iter()
        .map(|(text, token_tag)| {
            let mut tags = vec!["md-code"];
            if let Some(tag) = token_tag {
                tags.push(tag);
            }
            (text, tags)
        })
        .collect()
}

impl ChatView {
    pub fn new() -> Self { Self::new_with_palette(ChatPalette::default()) }

    pub fn new_with_palette(palette: ChatPalette) -> Self {
        let text = gtk::TextView::new();
        text.add_css_class("chat-transcript");
        text.set_editable(false);
        text.set_cursor_visible(false);
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let view = Self {
            text,
            tools,
            palette,
            tool_entries: Rc::new(RefCell::new(VecDeque::new())),
            show_tool_calls: Rc::new(Cell::new(true)),
            work_detail: Rc::new(Cell::new(WorkDetail::Detailed)),
            work_expanders: Rc::new(RefCell::new(Vec::new())),
            scroll: Rc::new(RefCell::new(None)),
            follow_output: Rc::new(Cell::new(true)),
            auto_scrolling: Rc::new(Cell::new(false)),
            scroll_pending: Rc::new(Cell::new(false)),
            tools_in_response: Rc::new(Cell::new(false)),
            path_ranges: Rc::new(RefCell::new(Vec::new())),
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
        match &palette.user_fg {
            Some(fg) => {
                if let Some(tag) = table.lookup("user-body") {
                    tag.set_property("foreground", fg.as_str());
                    tag.set_property("foreground-set", true);
                }
            }
            None => {
                if let Some(tag) = table.lookup("user-body") {
                    tag.set_property("foreground-set", false);
                }
            }
        }
        set("user-body", "paragraph-background", &palette.user_bg);
        set("assistant-body", "paragraph-background", &palette.agent_bg);
        for name in ["md-h1", "md-h2", "md-h3"] { set(name, "foreground", &palette.heading_fg); }
        set("md-bold", "foreground", &palette.bold_fg);
        set("md-code", "foreground", &palette.code_fg); set("md-code", "background", &palette.code_bg);
        for (name, color) in code_tag_colors(&palette) {
            set(name, "foreground", &color);
        }
        set("md-inline-code", "foreground", &palette.inline_fg); set("md-inline-code", "background", &palette.inline_bg);
        set("md-link", "foreground", &palette.link_fg);
        set("md-quote", "foreground", &palette.role_fg);
        match &palette.bold_number_fg {
            Some(fg) => {
                if let Some(tag) = table.lookup("md-number-marker") {
                    tag.set_property("foreground", fg.as_str());
                    tag.set_property("foreground-set", true);
                }
            }
            None => {
                if let Some(tag) = table.lookup("md-number-marker") {
                    tag.set_property("foreground-set", false);
                }
            }
        }
        match &palette.list_marker_fg {
            Some(fg) => {
                if let Some(tag) = table.lookup("md-list-marker") {
                    tag.set_property("foreground", fg.as_str());
                    tag.set_property("foreground-set", true);
                }
            }
            None => {
                if let Some(tag) = table.lookup("md-list-marker") {
                    tag.set_property("foreground-set", false);
                }
            }
        }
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
            self.ensure_list_marker_tag(&buffer, &self.palette);
            self.ensure_number_marker_tag(&buffer, &self.palette);
            self.ensure_code_token_tags(&buffer, &self.palette);
            return;
        }
        let p = &self.palette;
        buffer.create_tag(Some("role"), &[("weight", &700i32), ("foreground", &p.role_fg.as_str()), ("pixels-above-lines", &8i32)]);
        let user_body = buffer.create_tag(Some("user-body"), &[("paragraph-background", &p.user_bg.as_str()), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        if let (Some(tag), Some(fg)) = (user_body, p.user_fg.as_ref()) {
            tag.set_property("foreground", fg.as_str());
            tag.set_property("foreground-set", true);
        }
        buffer.create_tag(Some("assistant-body"), &[("paragraph-background", &p.agent_bg.as_str()), ("left-margin", &16i32), ("right-margin", &16i32), ("pixels-above-lines", &6i32), ("pixels-below-lines", &6i32)]);
        // `md-bold` is created before the heading tags on purpose. GTK resolves
        // a property conflict in favour of the tag that appears later in the
        // table, so a bold span inside a heading keeps the heading colour
        // instead of taking `bold_fg`.
        buffer.create_tag(Some("md-bold"), &[("weight", &700i32), ("foreground", &p.bold_fg.as_str())]);
        buffer.create_tag(Some("md-h1"), &[("weight", &800i32), ("scale", &1.6f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &10i32)]);
        buffer.create_tag(Some("md-h2"), &[("weight", &700i32), ("scale", &1.35f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &8i32)]);
        buffer.create_tag(Some("md-h3"), &[("weight", &700i32), ("scale", &1.15f64), ("foreground", &p.heading_fg.as_str()), ("pixels-above-lines", &6i32)]);
        buffer.create_tag(Some("md-code"), &[("family", &"monospace"), ("foreground", &p.code_fg.as_str()), ("background", &p.code_bg.as_str())]);
        buffer.create_tag(Some("md-inline-code"), &[("family", &"monospace"), ("foreground", &p.inline_fg.as_str()), ("background", &p.inline_bg.as_str())]);
        // A path inside inline code inherits that tag's background, which makes
        // it read as a code chip rather than a link. This tag clears the
        // background and the monospace family so the path looks like a link.
        buffer.create_tag(Some("md-link"), &[
            ("foreground", &p.link_fg.as_str()),
            ("underline", &gtk::pango::Underline::Single),
            ("underline-rgba", &gtk::gdk::RGBA::new(0.0, 0.4, 0.8, 1.0)),
            ("background-set", &false),
            ("family-set", &false),
        ]);
        buffer.create_tag(Some("md-quote"), &[("foreground", &p.role_fg.as_str()), ("style", &gtk::pango::Style::Italic)]);
        buffer.create_tag(Some("md-list"), &[("left-margin", &20i32)]);
        self.ensure_list_marker_tag(&buffer, &self.palette);
        self.ensure_number_marker_tag(&buffer, &self.palette);
        self.ensure_code_token_tags(&buffer, &self.palette);
    }

    fn ensure_number_marker_tag(&self, buffer: &gtk::TextBuffer, palette: &ChatPalette) {
        if buffer.tag_table().lookup("md-number-marker").is_some() {
            return;
        }
        let tag = buffer.create_tag(Some("md-number-marker"), &[]);
        if let (Some(tag), Some(fg)) = (tag, palette.bold_number_fg.as_ref()) {
            tag.set_property("foreground", fg.as_str());
            tag.set_property("foreground-set", true);
        }
    }

    fn ensure_list_marker_tag(&self, buffer: &gtk::TextBuffer, palette: &ChatPalette) {
        if buffer.tag_table().lookup("md-list-marker").is_some() {
            return;
        }
        let tag = buffer.create_tag(Some("md-list-marker"), &[]);
        if let (Some(tag), Some(fg)) = (tag, palette.list_marker_fg.as_ref()) {
            tag.set_property("foreground", fg.as_str());
            tag.set_property("foreground-set", true);
        }
    }

    fn ensure_code_token_tags(&self, buffer: &gtk::TextBuffer, palette: &ChatPalette) {
        for (name, color) in code_tag_colors(palette) {
            if buffer.tag_table().lookup(name).is_none() {
                buffer.create_tag(Some(name), &[("foreground", &color.as_str())]);
            }
        }
    }

    pub fn tool_card_count(&self) -> usize { self.tool_entries.borrow().len() }

    pub fn clear(&self) {
        self.text.buffer().set_text("");
        while let Some(child) = self.tools.first_child() { self.tools.remove(&child); }
        self.tool_entries.borrow_mut().clear();
        self.path_ranges.borrow_mut().clear();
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

    /// Tag the paths in a buffer range so the text view can click and
    /// right-click them.
    ///
    /// The buffer text has to be walked rather than read with
    /// `TextBuffer::text`, because tool cards are child anchors: they occupy one
    /// character in the buffer but are omitted by that API. Skipping them
    /// shifted every path range by one character per tool card, which cut
    /// later links in half and could apply the link colour to unrelated words.
    fn tag_paths(&self, start_offset: i32, end_offset: i32) {
        if end_offset <= start_offset { return; }
        let buffer = self.text.buffer();
        let mut region = String::new();
        let mut iter = buffer.iter_at_offset(start_offset);
        while iter.offset() < end_offset {
            if iter.child_anchor().is_some() {
                region.push('\u{fffc}');
            } else {
                region.push(iter.char());
            }
            if !iter.forward_char() { break; }
        }
        for hit in crate::paths::find_paths(&region) {
            let from = start_offset + hit.offset as i32;
            let to = from + hit.length as i32;
            if to <= from { continue; }
            let (a, b) = (buffer.iter_at_offset(from), buffer.iter_at_offset(to));
            if let Some(code) = buffer.tag_table().lookup("md-inline-code") {
                buffer.remove_tag(&code, &a, &b);
            }
            buffer.apply_tag_by_name("md-link", &buffer.iter_at_offset(from), &buffer.iter_at_offset(to));
            self.path_ranges.borrow_mut().push((from, to, hit.path));
        }
    }

    /// Path under `offset`, if any.
    pub fn path_at(&self, offset: i32) -> Option<String> {
        let ranges = self.path_ranges.borrow();
        ranges.iter().rev().find(|(from, to, _)| offset >= *from && offset < *to).map(|(_, _, path)| path.clone())
    }

    /// Number of path ranges recorded so far; for diagnostics.
    pub fn path_ranges_len(&self) -> usize { self.path_ranges.borrow().len() }

    /// Open the path under `offset`. Returns true when one was found.
    pub fn open_path_at(&self, offset: i32) -> bool {
        let Some(path) = self.path_at(offset) else { return false };
        if let Some(display) = gtk::gdk::Display::default() {
            let _ = display.clipboard().set_text(&path);
        }
        open_with_desktop(&path);
        true
    }

    /// Show a context menu for the path under the pointer.
    pub fn path_menu_at(&self, widget: &impl IsA<gtk::Widget>, offset: i32, x: f64, y: f64) -> bool {
        let Some(path) = self.path_at(offset) else { return false };
        let popover = gtk::Popover::new();
        popover.set_parent(widget);
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        list.set_margin_top(6); list.set_margin_bottom(6); list.set_margin_start(6); list.set_margin_end(6);
        let open = gtk::Button::with_label("Open");
        let open_path = path.clone();
        let popover_open = popover.clone();
        open.connect_clicked(move |_| { open_with_desktop(&open_path); popover_open.popdown(); });
        let reveal = gtk::Button::with_label("Show in file manager");
        let reveal_path = path.clone();
        let popover_reveal = popover.clone();
        reveal.connect_clicked(move |_| {
            if let Some(dir) = std::path::Path::new(&expand_home(&reveal_path)).parent() {
                let _ = std::process::Command::new("gio").arg("open").arg(dir).spawn();
            }
            popover_reveal.popdown();
        });
        let copy = gtk::Button::with_label("Copy path");
        let copy_path = path.clone();
        let popover_copy = popover.clone();
        copy.connect_clicked(move |_| {
            if let Some(display) = gtk::gdk::Display::default() { display.clipboard().set_text(&copy_path); }
            popover_copy.popdown();
        });
        for button in [&open, &reveal, &copy] {
            button.add_css_class("flat");
            button.set_halign(gtk::Align::Fill);
            list.append(button);
        }
        popover.set_child(Some(&list));
        popover.popup();
        true
    }

    /// Install the link styling used by the path widgets.
    ///
    /// The colour comes from the palette rather than a fixed value, so a path
    /// matches the theme's link colour instead of staying GitHub blue on every
    /// theme.
    pub fn attach_path_style(&self) {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(&format!(
            "label.path-link {{ color: {}; text-decoration-line: underline; }}",
            self.palette.link_fg
        ));
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
            );
        }
    }

    /// Install left-click and right-click handling for paths in the chat text.
    ///
    /// Child path widgets carry their own gestures; these handlers cover paths
    /// that sit inside headings, quotes, lists, bold, or inline code.
    pub fn attach_path_handlers(&self) {
        let path_click = gtk::GestureClick::new();
        path_click.set_button(1);
        path_click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let chat_click = self.text.clone();
        let click_paths = self.clone();
        path_click.connect_pressed(move |gesture, _, x, y| {
            let (bx, by) =
                chat_click.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            if let Some(iter) = chat_click.iter_at_location(bx, by) {
                if click_paths.open_path_at(iter.offset()) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        self.text.add_controller(path_click);

        let path_menu = gtk::GestureClick::new();
        path_menu.set_button(3);
        path_menu.set_propagation_phase(gtk::PropagationPhase::Capture);
        let menu_chat = self.text.clone();
        let menu_paths = self.clone();
        path_menu.connect_pressed(move |gesture, _, x, y| {
            let (bx, by) =
                menu_chat.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            if let Some(iter) = menu_chat.iter_at_location(bx, by) {
                if menu_paths.path_menu_at(&menu_chat, iter.offset(), x, y) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        self.text.add_controller(path_menu);
    }

    /// Render a path as a clickable child widget.
    ///
    /// A TextView paints its own I-beam cursor and ignores a cursor set on the
    /// widget, but a child widget inside it keeps whatever cursor it is given.
    /// That is the only reliable way to show a pointing hand over a link.
    fn insert_path_widget(&self, path: &str) {
        let label = gtk::Label::new(Some(path));
        label.set_xalign(0.0);
        label.add_css_class("path-link");

        let click = gtk::GestureClick::new();
        click.set_button(1);
        let click_path = path.to_string();
        click.connect_released(move |_, _, _, _| open_with_desktop(&click_path));
        label.add_controller(click);

        let menu = gtk::GestureClick::new();
        menu.set_button(3);
        let menu_path = path.to_string();
        let menu_label = label.clone();
        menu.connect_pressed(move |gesture, _, x, y| {
            show_path_menu(&menu_label, &menu_path, x, y);
            gesture.set_state(gtk::EventSequenceState::Claimed);
        });
        label.add_controller(menu);

        self.insert_inline(&label);
    }

    fn append_code_line(&self, buffer: &gtk::TextBuffer, line: &str, language: Option<&str>) {
        let mut iter = buffer.end_iter();
        for (text, tags) in code_segments(line, language) {
            if text.is_empty() { continue; }
            buffer.insert_with_tags_by_name(&mut iter, &text, &tags);
        }
        buffer.insert(&mut iter, "\n");
    }

    pub fn append_markdown(&self, text: &str) {
        // Models frequently begin with several blank lines; rendering them
        // after the role label creates a large empty gap above the answer.
        let text = text.trim_start_matches(|character| character == '\n' || character == '\r');
        let buffer = self.text.buffer();
        self.ensure_tags();
        let start_offset = buffer.end_iter().offset();
        let lines: Vec<&str> = text.lines().collect();
        let kinds = classify_markdown(&lines);
        let languages = code_block_languages(&lines);
        for (index, line) in lines.iter().copied().enumerate() {
            let trimmed = line.trim_start();
            if kinds[index] == MdLine::Fence { continue; }
            if kinds[index] == MdLine::Code {
                self.append_code_line(&buffer, line, languages[index]);
                continue;
            }
            let (tag, content, marker) = if let Some((marker, content)) = list_marker(trimmed) {
                (Some("md-list"), content, Some(marker))
            } else if let Some(value) = trimmed.strip_prefix("### ") { (Some("md-h3"), value, None) }
                else if let Some(value) = trimmed.strip_prefix("## ") { (Some("md-h2"), value, None) }
                else if let Some(value) = trimmed.strip_prefix("# ") { (Some("md-h1"), value, None) }
                else if let Some(value) = trimmed.strip_prefix("> ") { (Some("md-quote"), value, None) }
                else { (None, line, None) };
            let leading = &line[..line.len() - trimmed.len()];
            if let Some(tag) = tag {
                // Keep the indentation the author wrote; it used to be dropped
                // for headings, quotes, and list items.
                if !leading.is_empty() {
                    let mut iter = buffer.end_iter();
                    buffer.insert(&mut iter, leading);
                }
                if let Some(marker) = marker {
                    let mut iter = buffer.end_iter();
                    buffer.insert_with_tags_by_name(&mut iter, &marker, &[tag, "md-list-marker"]);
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
                // A plain-line path outside inline markup becomes a child
                // widget, so it carries a pointing-hand cursor. A path inside
                // `code` or **bold** must stay as text: splitting there would
                // leave the opening/closing markers behind and break the span.
                let hits = crate::paths::find_paths(content);
                let path_in_span = hits
                    .iter()
                    .any(|hit| path_overlaps_inline_span(content, hit.offset, hit.length));
                if hits.is_empty() || path_in_span {
                    self.append_inline(content);
                    let mut end = buffer.end_iter();
                    buffer.insert(&mut end, "\n");
                } else {
                    let mut cursor = 0usize;
                    let chars: Vec<char> = content.chars().collect();
                    for hit in &hits {
                        if hit.offset > cursor {
                            let before: String = chars[cursor..hit.offset].iter().collect();
                            self.append_inline(&before);
                        }
                        self.insert_path_widget(&hit.path);
                        cursor = hit.offset + hit.length;
                    }
                    if cursor < chars.len() {
                        let rest: String = chars[cursor..].iter().collect();
                        self.append_inline(&rest);
                    }
                    let mut end = buffer.end_iter();
                    buffer.insert(&mut end, "\n");
                }
            }
        }
        // Styled blocks still get the underline treatment.
        let end_offset = buffer.end_iter().offset();
        self.tag_paths(start_offset, end_offset);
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
        let languages = code_block_languages(&raw);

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
                MdLine::Code => (line_start, code_segments(line, languages[index])),
                MdLine::H1 => (line_start + leading, inline_segments(trimmed.strip_prefix("# ").unwrap_or(trimmed), &["md-h1"])),
                MdLine::H2 => (line_start + leading, inline_segments(trimmed.strip_prefix("## ").unwrap_or(trimmed), &["md-h2"])),
                MdLine::H3 => (line_start + leading, inline_segments(trimmed.strip_prefix("### ").unwrap_or(trimmed), &["md-h3"])),
                MdLine::Quote => (line_start + leading, inline_segments(trimmed.strip_prefix("> ").unwrap_or(trimmed), &["md-quote"])),
                MdLine::List => {
                    let (marker, rest) = list_marker(trimmed).unwrap_or(("\u{2022} ".to_string(), trimmed));
                    let mut segs = vec![(marker, vec!["md-list", "md-list-marker"])];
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
            // The live path styles in place and never goes through
        // `append_markdown`, so paths must be tagged here too.
        self.tag_paths(start_offset, end_offset);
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

    fn tool_visible(&self) -> bool {
        self.show_tool_calls.get() && self.work_detail.get() != WorkDetail::Compact
    }

    fn refresh_tool_visibility(&self) {
        let visible = self.tool_visible();
        for entry in self.tool_entries.borrow().iter() {
            entry.widget.set_visible(visible);
        }
    }

    pub fn add_tool_output(&self, label: &str, text: &str) {
        let content = gtk::Label::new(Some(text));
        content.set_xalign(0.0); content.set_wrap(true); content.set_selectable(true);
        let expander = gtk::Expander::new(Some(label)); expander.set_child(Some(&content));
        expander.add_css_class("tool-card");
        expander.set_margin_start(12); expander.set_margin_end(12); expander.set_margin_bottom(4);
        expander.set_visible(self.tool_visible());
        let anchor = self.insert_inline(&expander);
        self.track_tool(anchor, expander.upcast());
        self.scroll_to_bottom();
    }

    pub fn set_work_detail(&self, detail: WorkDetail) {
        self.work_detail.set(detail);
        self.refresh_tool_visibility();
    }

    pub fn set_show_tool_calls(&self, show: bool) {
        self.show_tool_calls.set(show);
        self.refresh_tool_visibility();
    }

    pub fn collapse_work(&self) {
        for expander in self.work_expanders.borrow().iter() {
            expander.set_expanded(false);
        }
    }

    pub fn add_reasoning(&self, text: &str) -> (gtk::Expander, gtk::Label) {
        // The expander is a child anchor in the same buffer. Keep it by
        // styling the response in place at finish; otherwise a reasoning-only
        // reply is deleted and re-rendered from the final text, losing the
        // trace.
        self.tools_in_response.set(true);
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0); label.set_wrap(true); label.set_selectable(true);
        // Child widgets anchored in a GtkTextView are allocated only their
        // minimum width. Without a floor, a wrapped reasoning trace collapses
        // into a very narrow column instead of using the chat width.
        label.set_width_chars(80);
        let detail = self.work_detail.get();
        let expanded = matches!(detail, WorkDetail::Detailed | WorkDetail::Verbose);
        let header = if expanded { "Thinking".to_string() } else { reasoning_label(text, true) };
        let expander = gtk::Expander::new(Some(&header));
        expander.set_tooltip_text(Some("Click to show the full reasoning trace"));
        expander.set_visible(detail != WorkDetail::Compact);
        expander.set_expanded(expanded);
        expander.set_child(Some(&label));
        self.work_expanders.borrow_mut().push(expander.clone());
        self.insert_inline(&expander);
        let view = self.clone();
        let expander_live = expander.clone();
        let label_toggle = label.clone();
        expander.connect_notify_local(Some("expanded"), move |expander, _| {
            if expander.is_expanded() {
                expander.set_label(Some("Thinking"));
            } else {
                expander.set_label(Some(&reasoning_label(&label_toggle.text(), false)));
            }
        });
        // Keep the collapsed header in step with the streaming trace. While
        // expanded the full trace is visible, so a live summary would duplicate
        // the text at the top and the bottom.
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
                let open = gtk::Button::from_icon_name("document-open-symbolic");
                open.add_css_class("flat");
                open.set_tooltip_text(Some("Open file"));
                let path_open = path.clone();
                open.connect_clicked(move |_| { let _ = std::process::Command::new("xdg-open").arg(&path_open).spawn(); });
                header.append(&title); header.append(&stats); header.append(&copy); header.append(&open);
                let details = gtk::Expander::new(Some("Details"));
                let detail_box = gtk::Box::new(gtk::Orientation::Vertical, 4); detail_box.append(&args); detail_box.append(&result);
                details.set_child(Some(&detail_box));
                details.set_expanded(false);
                self.work_expanders.borrow_mut().push(details.clone());
                let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
                body.set_margin_top(8); body.set_margin_bottom(8); body.set_margin_start(10); body.set_margin_end(10);
                body.append(&header); body.append(&details);
                let frame = gtk::Frame::new(None); frame.add_css_class("file-card"); frame.set_child(Some(&body));
                frame.set_margin_start(12); frame.set_margin_end(12); frame.set_margin_bottom(4);
                frame.set_visible(self.tool_visible());
                let anchor = self.insert_inline(&frame);
                self.track_tool(anchor, frame.upcast());
                self.scroll_to_bottom();
                return ToolCard { args, result, file: Some((stats, path)) };
            }
        }
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4); content.append(&args); content.append(&result);
        let expander = gtk::Expander::new(Some(&format!("Tool: {name}"))); expander.set_child(Some(&content));
        expander.set_visible(self.tool_visible());
        // Keep every tool card collapsed while the reply streams. Tool output
        // can be very long, and seeing it inline pushed the assistant's actual
        // answer away. The step remains visible and the user can open it to
        // inspect inputs and output.
        expander.set_expanded(false);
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
            let button = gtk::Button::from_icon_name("go-jump-symbolic");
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
    use super::{
        classify_markdown, code_block_languages, code_segments, code_tag_colors, inline_segments,
        inline_spans, list_marker, numbered_prefix, path_overlaps_inline_span, shell_code_tokens,
        ChatPalette, MdLine,
    };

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

    #[test]
    fn paths_inside_inline_spans_are_not_split_into_widgets() {
        assert!(path_overlaps_inline_span("x `/tmp/a.md`", 3, 9));
        assert!(!path_overlaps_inline_span("x `/tmp` /tmp/a.md", 9, 9));
        assert!(path_overlaps_inline_span("x **/tmp/a.md**", 4, 9));
    }

    #[test]
    fn code_fences_carry_their_language() {
        let languages = code_block_languages(&["```bash", "echo hi", "```", "prose"]);
        assert_eq!(languages, vec![None, Some("sh"), None, None]);
        let unknown = code_block_languages(&["```nope", "echo hi", "```"]);
        assert_eq!(unknown, vec![None, None, None]);
    }

    #[test]
    fn ordered_lists_keep_their_numbers() {
        assert_eq!(
            list_marker("2. Or reset selectively:"),
            Some(("2. ".to_string(), "Or reset selectively:"))
        );
        assert_eq!(
            list_marker("- Bullet item"),
            Some(("\u{2022} ".to_string(), "Bullet item"))
        );
        let kinds = classify_markdown(&["1. One", "2. Two", "- Three"]);
        assert_eq!(kinds, vec![MdLine::List, MdLine::List, MdLine::List]);
    }

    #[test]
    fn bold_numbered_steps_get_a_marker_segment() {
        assert_eq!(numbered_prefix("10. Ten"), Some(4));
        assert_eq!(numbered_prefix("Reset"), None);
        let segments = inline_segments("**1. Reset all GNOME settings:**", &[]);
        let joined: String = segments.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(joined, "1. Reset all GNOME settings:");
        assert!(segments.iter().any(|(text, tags)| text == "1. " && tags.contains(&"md-number-marker")));
        assert!(segments.iter().any(|(text, tags)| text == "Reset all GNOME settings:" && tags.contains(&"md-bold")));
    }

    #[test]
    fn cobalt_overrides_only_the_comment_tag() {
        let mut palette = ChatPalette::default();
        palette.code_fg = "#FFFFFF".into();
        palette.syntax_dark = None;
        palette.code_comment_fg = Some("#6FCF97".into());
        let colors = code_tag_colors(&palette);
        assert!(colors.iter().any(|(name, color)| *name == "md-code-comment" && color == "#6FCF97"));
        assert!(colors.iter().any(|(name, color)| *name == "md-code-keyword" && color == "#FFFFFF"));
    }

    #[test]
    fn shell_tokens_preserve_every_character() {
        for line in [
            "echo \"hello\" | sudo tee /tmp/x",
            "if [[ $EUID -ne 0 ]]; then",
            "# Create the wakeup.sh script",
            "echo \"# not a comment\"",
        ] {
            let joined: String = shell_code_tokens(line).into_iter().map(|(text, _)| text).collect();
            assert_eq!(joined, line);
        }
    }

    #[test]
    fn shell_tokens_highlight_builder_roles() {
        let tokens = shell_code_tokens("echo \"hello\" | sudo tee /tmp/x");
        assert!(tokens.iter().any(|(text, tag)| text == "echo" && *tag == Some("md-code-function")));
        assert!(tokens.iter().any(|(text, tag)| text == "\"hello\"" && *tag == Some("md-code-string")));
        assert!(tokens.iter().any(|(text, tag)| text == "|" && *tag == Some("md-code-operator")));
        assert!(tokens.iter().any(|(text, tag)| text == "sudo" && *tag == Some("md-code-function")));
        assert!(tokens.iter().any(|(text, tag)| text == "tee" && *tag == Some("md-code-function")));
    }

    #[test]
    fn shell_comments_and_keywords_are_colored() {
        let comment = shell_code_tokens("# script setup");
        assert_eq!(comment.last().map(|(_, tag)| *tag), Some(Some("md-code-comment")));

        let tokens = shell_code_tokens("if [[ $EUID -ne 0 ]]; then");
        assert!(tokens.iter().any(|(text, tag)| text == "if" && *tag == Some("md-code-keyword")));
        assert!(tokens.iter().any(|(text, tag)| text == "$EUID" && *tag == Some("md-code-variable")));
        assert!(tokens.iter().any(|(text, tag)| text == "then" && *tag == Some("md-code-keyword")));
    }

    #[test]
    fn non_shell_code_keeps_the_base_code_tag() {
        let segments = code_segments("fn main() {}", Some("rust"));
        assert_eq!(segments, vec![("fn main() {}".to_string(), vec!["md-code"])]);
    }
}

#[cfg(test)]
mod path_widget_tests {
    // The widget insertion is exercised by the app; these assert the pure
    // helpers it relies on.
    use crate::paths::{find_paths, is_file_path};

    #[test]
    fn plain_line_paths_are_found_for_widget_rendering() {
        let hits = find_paths("Image saved to ~/Pictures/icon.png");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "~/Pictures/icon.png");
        assert!(is_file_path(&hits[0].path));
    }

    #[test]
    fn directory_paths_are_found_too() {
        let hits = find_paths("look in ~/Documents");
        assert_eq!(hits[0].path, "~/Documents");
        assert!(!is_file_path(&hits[0].path));
    }
}
