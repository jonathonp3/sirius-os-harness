//! Approval dialog helpers shared by the GTK apps.
//!
//! Tool arguments can be arbitrarily long. Putting them straight into a native
//! MessageDialog body makes the dialog grow until the response buttons are
//! pushed off the bottom of the window, so the user cannot approve or deny.
//! These helpers bound the body instead of replacing the native dialog, which
//! keeps the platform look and avoids a second dialog implementation.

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

/// Bounded preview of tool arguments for the approval dialog body.
///
/// The native dialog grows to fit its body, so a large tool payload pushes the
/// response buttons off the bottom of the window. Cap the preview at a few
/// lines and characters, and say so, rather than showing the whole payload.
pub fn approval_preview(arguments: &str, max_lines: usize, max_chars: usize) -> String {
    let trimmed = arguments.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut preview = String::new();
    let mut lines = 0;
    for line in trimmed.lines() {
        if lines >= max_lines {
            break;
        }
        if !preview.is_empty() {
            preview.push('\n');
        }
        preview.push_str(line);
        lines += 1;
    }
    let truncated_lines = trimmed.lines().count() > max_lines;
    let truncated_chars = preview.chars().count() > max_chars;
    if truncated_chars {
        preview = preview.chars().take(max_chars.saturating_sub(1)).collect();
        preview.push('…');
    } else if truncated_lines {
        preview.push_str("\n…");
    }
    preview
}

/// Body text for an approval dialog: tool name, bounded argument preview, and
/// the reason. Kept short so the dialog never exceeds the window height.
pub fn approval_body(name: &str, arguments: &str, reason: &str) -> String {
    const MAX_LINES: usize = 6;
    const MAX_CHARS: usize = 400;
    let preview = approval_preview(arguments, MAX_LINES, MAX_CHARS);
    let mut body = String::new();
    if !preview.is_empty() {
        body.push_str(&preview);
    }
    let reason = reason.trim();
    if !reason.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(reason);
    }
    if body.is_empty() {
        body.push_str(name);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::{approval_body, approval_preview, approval_summary};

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

    #[test]
    fn preview_caps_line_count() {
        let many = (1..=20)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let preview = approval_preview(&many, 6, 400);
        assert_eq!(preview.lines().count(), 7);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn preview_caps_character_count() {
        let wide = "y".repeat(2000);
        let preview = approval_preview(&wide, 6, 400);
        assert_eq!(preview.chars().count(), 400);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn preview_keeps_short_input_intact() {
        assert_eq!(approval_preview("git status", 6, 400), "git status");
    }

    #[test]
    fn preview_handles_empty() {
        assert_eq!(approval_preview("   ", 6, 400), "");
    }

    #[test]
    fn body_includes_reason_after_preview() {
        let body = approval_body("bash", "ls -la", "Reads the directory");
        assert!(body.contains("ls -la"));
        assert!(body.contains("Reads the directory"));
    }

    #[test]
    fn body_is_bounded_for_huge_payload() {
        let huge = "z".repeat(10_000);
        let body = approval_body("bash", &huge, "reason");
        assert!(body.chars().count() < 500);
    }
}
