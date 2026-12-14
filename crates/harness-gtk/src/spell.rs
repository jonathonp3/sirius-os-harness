//! Spell-check wiring shared by the GTK apps.
//!
//! libspelling checks text as it is typed, but a bulk insert (paste) is
//! deferred: the engine debounces invalidation by 100 ms at low priority and
//! stops collecting after a 1000-character watermark, so pasted text can sit
//! unchecked until something else nudges the engine. Clicking into the text
//! moves the cursor, which re-checks only the single word under the cursor -
//! that is why a pasted paragraph shows no underlines until it is clicked.
//!
//! Forcing `invalidate_all()` once the paste has landed makes the whole buffer
//! get checked, which is what a user expects after pasting.

use gtk::prelude::*;
use gtk4 as gtk;

/// Attach a paste handler that re-checks the whole buffer.
///
/// Call after the buffer has a [`libspelling::TextBufferAdapter`] attached.
/// The re-check is deferred by one main-loop turn so it runs after the paste
/// has actually been committed to the buffer.
pub fn recheck_after_paste(
    buffer: &impl IsA<gtk::TextBuffer>,
    adapter: &libspelling::TextBufferAdapter,
) {
    let adapter = adapter.clone();
    buffer.connect_paste_done(move |buffer, _clipboard| {
        let adapter = adapter.clone();
        let buffer = buffer.clone();
        gtk::glib::idle_add_local_once(move || {
            if buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .trim()
                .is_empty()
            {
                return;
            }
            adapter.invalidate_all();
        });
    });
}

#[cfg(test)]
mod tests {
    // The behaviour under test is a GTK signal connection, which needs a
    // display. The logic itself is a single invalidate_all() call, so there is
    // nothing meaningful to unit test without a main loop.
}
