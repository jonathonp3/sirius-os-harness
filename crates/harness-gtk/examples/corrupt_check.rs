//! Feeds realistic assistant output through the in-place styler and checks
//! that no character is lost or replaced.
use gtk::prelude::*;
use gtk4 as gtk;
use harness_gtk::view::ChatView;

fn render(md: &str) -> String {
    let view = ChatView::new();
    view.append_role("Agent");
    let mark = view.begin_assistant();
    for chunk in md.split_inclusive('\n') {
        view.append_text(chunk);
    }
    view.finish_assistant_with(&mark, md);
    let buffer = view.text.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

/// What the text should look like: markers removed, bullets substituted.
fn expected(md: &str) -> String {
    let mut out = String::from("\nAgent\n");
    let mut in_code = false;
    for line in md.trim_start_matches('\n').lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let lead = &line[..line.len() - t.len()];
        let (bullet, body) = if let Some(v) = t.strip_prefix("### ") {
            (false, v)
        } else if let Some(v) = t.strip_prefix("## ") {
            (false, v)
        } else if let Some(v) = t.strip_prefix("# ") {
            (false, v)
        } else if let Some(v) = t.strip_prefix("> ") {
            (false, v)
        } else if let Some(v) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            (true, v)
        } else {
            (false, t)
        };
        out.push_str(lead);
        if bullet {
            out.push_str("\u{2022} ");
        }
        out.push_str(&body.replace("**", "").replace('`', ""));
        out.push('\n');
    }
    out
}

fn main() {
    gtk::init().unwrap();
    let cases: Vec<(&str, &str)> = vec![
        ("prose with bold", "The GTK bug came from a buffer where cards are anchors.\n\nElectron has no such constraint:\n\n- `Markdown.tsx` is **byte-identical** in both apps\n- `marked.parse()` runs in a `useMemo` keyed on `text`, so it re-parses on every token\n- Tool cards render as sibling JSX, not inside the tree\n"),
        ("dash-only list line", "- a\n-\n- c\n"),
        ("list then prose", "- one\n- two\n\nAfter the list.\n"),
        ("nested indent", "   ## Indented\n    - nested item\n"),
        ("bold inside list", "- **bold** item here\n"),
        ("empty region", ""),
        ("heading no text", "## \nafter\n"),
        ("code before bold", "Use `x` and **y** here.\n"),
        ("bold before code", "Use **y** and `x` here.\n"),
        ("inline in list", "- first `item` here\n- second **bold** item\n"),
        ("heading with bold", "## One **difference** between them\n"),
        ("heading then body", "## Heading\n\nBody **bold** text.\n"),
        ("list after heading", "## H\n\n- one\n- two\n"),
    ];
    let mut failures = 0;
    for (name, md) in cases {
        let got = render(md);
        let want = expected(md);
        if got == want {
            println!("PASS  {name}");
        } else {
            failures += 1;
            println!("FAIL  {name}");
            println!("  want {want:?}");
            println!("  got  {got:?}");
        }
    }
    println!("\n{failures} failing case(s)");
}
