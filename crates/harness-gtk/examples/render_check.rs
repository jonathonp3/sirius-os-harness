//! Renders a streamed response the way the live app does, then dumps the
//! buffer text so the in-place styling can be compared against a reload.
use gtk4 as gtk;
use gtk::prelude::*;
use harness_gtk::view::ChatView;

fn main() {
    gtk::init().unwrap();

    // Case 1: plain response streamed as raw markdown.
    let view = ChatView::new();
    view.append_role("Agent");
    let mark = view.begin_assistant();
    let streamed = "## Heading two\n\nSome **bold** and `code`.\n\n- first\n- second\n\n```\nlet x = 1;\n```\n\n> quoted\n";
    for line in streamed.split_inclusive('\n') {
        view.append_text(line);
    }
    view.finish_assistant_with(&mark, streamed);
    let buffer = view.text.buffer();
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
    println!("---CASE 1 (no tools)---\n{text}---END---");
    for tag in ["md-h2", "md-bold", "md-inline-code", "md-list", "md-code", "md-quote"] {
        println!("TAG {tag} = {}", count_tag(&buffer, tag));
    }

    // Case 2: a tool card sits inside the response. Finishing must style the
    // text without destroying the card.
    let view2 = ChatView::new();
    view2.append_role("Agent");
    let mark2 = view2.begin_assistant();
    view2.append_text("## With a tool\n\n- item one\n");
    view2.add_tool_output("bash", "echo hi");
    view2.append_text("Done **now**.\n");
    println!("TOOLS_IN_RESPONSE = {}", view2.tools_in_response());
    view2.finish_assistant_with(&mark2, "## With a tool\n\n- item one\nDone **now**.\n");
    let buffer2 = view2.text.buffer();
    let text2 = buffer2.text(&buffer2.start_iter(), &buffer2.end_iter(), false).to_string();
    println!("---CASE 2 (tool card)---\n{text2}---END---");
    println!("TAG md-h2 = {}", count_tag(&buffer2, "md-h2"));
    println!("TAG md-list = {}", count_tag(&buffer2, "md-list"));
    println!("TAG md-bold = {}", count_tag(&buffer2, "md-bold"));
    println!("ANCHORS = {}", count_anchors(&buffer2));

    // Case 3: reasoning without any tool cards. Finishing must keep the
    // reasoning anchor instead of deleting it and rebuilding only the answer.
    let view3 = ChatView::new();
    view3.append_role("Agent");
    let mark3 = view3.begin_assistant();
    view3.add_reasoning("first thought\nsecond thought");
    view3.append_text("Final answer.\n");
    view3.finish_assistant_with(&mark3, "Final answer.\n");
    let buffer3 = view3.text.buffer();
    println!("REASONING_ANCHORS = {}", count_anchors(&buffer3));
    assert_eq!(
        count_anchors(&buffer3),
        1,
        "finishing must preserve the reasoning expander"
    );
}

fn count_anchors(buffer: &gtk::TextBuffer) -> i32 {
    let mut count = 0;
    let mut iter = buffer.start_iter();
    loop {
        if iter.child_anchor().is_some() { count += 1; }
        if !iter.forward_char() { break; }
    }
    count
}

fn count_tag(buffer: &gtk::TextBuffer, tag: &str) -> i32 {
    let Some(tag) = buffer.tag_table().lookup(tag) else { return -1 };
    let mut count = 0;
    let mut iter = buffer.start_iter();
    loop {
        if iter.has_tag(&tag) { count += 1; }
        if !iter.forward_char() { break; }
    }
    count
}
