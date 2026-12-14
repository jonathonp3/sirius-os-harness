use anyhow::Context;
use gtk4::prelude::*;
use harness_gtk::view::ChatView;

fn main() -> anyhow::Result<()> {
    gtk4::init().context("GTK init")?;
    let view = ChatView::new();
    for index in 0..6 {
        view.add_tool("read_file", &format!("{{\"path\":\"file-{index}.txt\"}}"));
    }
    assert_eq!(view.tool_card_count(), 4, "four-card retention cap");
    let tags = view.text.buffer().tag_table();
    for tag in [
        "user-body",
        "assistant-body",
        "md-quote",
        "md-list",
        "md-code",
        "md-inline-code",
    ] {
        assert!(tags.lookup(tag).is_some(), "missing tag {tag}");
    }
    println!("chatview retention and tags ok");
    Ok(())
}
