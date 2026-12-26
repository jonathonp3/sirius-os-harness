//! Renders a response with tool cards before paths and reports the live link
//! ranges. Used to compare the styled transcript with clickable path ranges.
use gtk4 as gtk;
use gtk::prelude::*;
use harness_gtk::view::ChatView;

const ANSWER: &str = "Done.\n\n**Documentation**\n- Appended a new section to `/var/home/jonathon/sirius-os/docs/sirius-os-rebrand.md`: rebrand notes.\n- Verified post-reboot: `plymouthd.defaults` → `Theme=spinner` (was `bgrt`).\n\nPlain path with code: `/etc/plymouth/plymouthd.conf` is updated.\n";

fn buffer_with_anchors(buffer: &gtk::TextBuffer) -> String {
    let mut out = String::new();
    let mut iter = buffer.start_iter();
    loop {
        if iter.child_anchor().is_some() {
            out.push('\u{fffc}');
        } else {
            out.push(iter.char());
        }
        if !iter.forward_char() {
            break;
        }
    }
    out
}

fn char_offset(text: &str, needle: &str) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let target: Vec<char> = needle.chars().collect();
    chars.windows(target.len()).position(|window| window == target)
}

fn main() {
    gtk::init().unwrap();
    let view = ChatView::new();
    view.append_role("Agent");
    let mark = view.begin_assistant();
    view.add_tool_output("bash", "echo hi");
    view.append_text(ANSWER);
    view.finish_assistant_with(&mark, ANSWER);
    let buffer = view.text.buffer();
    let text = buffer_with_anchors(&buffer);
    println!("---TEXT---\n{text}---END---");
    for needle in [
        "/var/home/jonathon/sirius-os/docs/sirius-os-rebrand.md",
        "Theme=spinner",
        "plymouthd.defaults",
        "/etc/plymouth/plymouthd.conf",
    ] {
        let Some(offset) = char_offset(&text, needle) else {
            println!("MISSING {needle:?}");
            continue;
        };
        let end = offset + needle.chars().count() - 1;
        let start_tags: Vec<String> = buffer
            .iter_at_offset(offset as i32)
            .tags()
            .iter()
            .filter_map(|tag| tag.name().map(|name| name.to_string()))
            .collect();
        let end_tags: Vec<String> = buffer
            .iter_at_offset(end as i32)
            .tags()
            .iter()
            .filter_map(|tag| tag.name().map(|name| name.to_string()))
            .collect();
        println!("NEEDLE {needle:?} offset={offset}");
        println!("  start_tags={start_tags:?}");
        println!("  end_tags={end_tags:?}");
        println!("  path_at_start={:?}", view.path_at(offset as i32));
        println!("  path_at_end={:?}", view.path_at(end as i32));
    }
    let Some(link) = buffer.tag_table().lookup("md-link") else { return };
    let mut ranges = Vec::new();
    let mut iter = buffer.start_iter();
    while !iter.is_end() {
        if !iter.has_tag(&link) {
            iter.forward_char();
            continue;
        }
        let start = iter.offset();
        while !iter.is_end() && iter.has_tag(&link) {
            iter.forward_char();
        }
        let end = iter.offset();
        let text = buffer
            .text(&buffer.iter_at_offset(start), &buffer.iter_at_offset(end), false)
            .to_string();
        ranges.push((start, end, text));
    }
    println!("LINK RANGES: {ranges:?}");
    for needle in [
        "/var/home/jonathon/sirius-os/docs/sirius-os-rebrand.md",
        "/etc/plymouth/plymouthd.conf",
    ] {
        let offset = char_offset(&text, needle).expect("path must be present") as i32;
        let end = offset + needle.chars().count() as i32 - 1;
        assert_eq!(view.path_at(offset), Some(needle.to_string()));
        assert_eq!(view.path_at(end), Some(needle.to_string()));
    }
    let theme = char_offset(&text, "Theme=spinner").expect("theme value must be present") as i32;
    assert_eq!(view.path_at(theme), None, "a non-path must not become a link");

    // Many hidden tool anchors accumulated during a long run. The answer sits
    // after them, which is how a one-character drift became the split path in
    // the reported transcript.
    let view_many = ChatView::new();
    view_many.append_role("Agent");
    let mark_many = view_many.begin_assistant();
    for index in 0..24 {
        view_many.add_tool_output("bash", &format!("echo {index}"));
    }
    view_many.append_text(ANSWER);
    view_many.finish_assistant_with(&mark_many, ANSWER);
    let buffer_many = view_many.text.buffer();
    let text_many = buffer_with_anchors(&buffer_many);
    println!("---MANY ANCHORS LINKED---");
    for needle in [
        "/var/home/jonathon/sirius-os/docs/sirius-os-rebrand.md",
        "Theme=spinner",
    ] {
        let Some(offset) = char_offset(&text_many, needle) else { continue };
        let end = offset + needle.chars().count() - 1;
        println!(
            "  {needle:?} start={:?} end={:?}",
            view_many.path_at(offset as i32),
            view_many.path_at(end as i32)
        );
    }
    for needle in [
        "/var/home/jonathon/sirius-os/docs/sirius-os-rebrand.md",
        "/etc/plymouth/plymouthd.conf",
    ] {
        let offset = char_offset(&text_many, needle).expect("path must be present") as i32;
        let end = offset + needle.chars().count() as i32 - 1;
        assert_eq!(view_many.path_at(offset), Some(needle.to_string()));
        assert_eq!(view_many.path_at(end), Some(needle.to_string()));
    }

    // No tools: finish_assistant_with rebuilds through append_markdown. A path
    // in inline code on a plain line must stay as a text link so the code
    // markers are stripped instead of leaking around a path widget.
    let view_plain = ChatView::new();
    view_plain.append_role("Agent");
    let mark_plain = view_plain.begin_assistant();
    view_plain.append_text(ANSWER);
    view_plain.finish_assistant_with(&mark_plain, ANSWER);
    let buffer_plain = view_plain.text.buffer();
    let text_plain = buffer_with_anchors(&buffer_plain);
    println!("---NO TOOLS TEXT---\n{text_plain}---END---");
    println!(
        "has literal backtick: {}",
        text_plain.contains('`')
    );
    assert!(!text_plain.contains('`'), "inline code markers must not leak");
    let plain_path = "/etc/plymouth/plymouthd.conf";
    let plain_offset = char_offset(&text_plain, plain_path).expect("path must be present") as i32;
    assert_eq!(view_plain.path_at(plain_offset), Some(plain_path.to_string()));
    view_plain.clear();
    assert_eq!(view_plain.path_at(plain_offset), None, "clearing must drop old ranges");
}
