//! Language detection shared by the composer and Markdown code blocks.

/// Normalise a Markdown fence info string or a language alias to a
/// GtkSourceView language id.
pub fn canonical_language(label: &str) -> Option<&'static str> {
    let label = label.trim().trim_start_matches('{').trim_end_matches('}').trim_start_matches('.');
    let name = label.split(|c: char| c.is_whitespace() || c == ',').next().unwrap_or("");
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "bash" | "sh" | "shell" | "zsh" | "console" => Some("sh"),
        "python" | "py" => Some("python"),
        "python3" => Some("python3"),
        "rust" | "rs" => Some("rust"),
        "javascript" | "js" => Some("js"),
        "json" => Some("json"),
        "ruby" => Some("ruby"),
        "perl" => Some("perl"),
        _ => None,
    }
}

fn shebang_language(first_line: &str) -> Option<&'static str> {
    let line = first_line.trim_start();
    let mut parts = line.strip_prefix("#!")?.split_whitespace();
    let raw_interpreter = parts.next()?.to_ascii_lowercase();
    let interpreter = if raw_interpreter.ends_with("/env") {
        let mut next = parts.next().unwrap_or("").to_ascii_lowercase();
        if next.starts_with('-') {
            next = parts.next().unwrap_or("").to_ascii_lowercase();
        }
        next
    } else {
        raw_interpreter
    };
    let program = interpreter.rsplit('/').next().unwrap_or("");
    if matches!(program, "sh" | "bash" | "zsh" | "dash" | "ksh") {
        return Some("sh");
    }
    if program.contains("python") { return Some("python"); }
    if program == "ruby" { return Some("ruby"); }
    if program == "perl" { return Some("perl"); }
    if program == "node" || program == "nodejs" { return Some("js"); }
    None
}

/// Detect whether a composer prompt should use shell syntax highlighting.
///
/// This deliberately stays conservative for prose: a shebang always wins, and
/// without one we require a command-like line plus shell syntax such as a pipe,
/// redirection, or variable expansion.
pub fn detect_prompt_language(text: &str) -> Option<&'static str> {
    let first = text.lines().find(|line| !line.trim().is_empty())?;
    if let Some(language) = shebang_language(first) {
        return Some(language);
    }
    let command_line = text.lines().any(|line| {
        let line = line.trim_start();
        line == "$"
            || line.starts_with("$ ")
            || ["sudo ", "echo ", "set -", "cd ", "cat ", "chmod ", "tee ", "ls ", "grep ", "awk ", "sed ", "udevadm "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
    });
    let shell_syntax = text.contains('|')
        || text.contains('>')
        || text.contains('$')
        || text.contains("&&")
        || text.contains("||")
        || text.contains(';')
        || text.contains("<<");
    if command_line && shell_syntax {
        return Some("sh");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fence_aliases_map_to_gtksourceview_ids() {
        assert_eq!(canonical_language("bash"), Some("sh"));
        assert_eq!(canonical_language("sh"), Some("sh"));
        assert_eq!(canonical_language("{.bash}"), Some("sh"));
        assert_eq!(canonical_language("python"), Some("python"));
        assert_eq!(canonical_language("rust"), Some("rust"));
        assert_eq!(canonical_language("unknown"), None);
    }

    #[test]
    fn shell_one_liner_is_recognized_in_the_composer() {
        assert_eq!(detect_prompt_language("echo enabled | sudo tee /sys/x"), Some("sh"));
    }

    #[test]
    fn shebang_wins_even_without_shell_syntax() {
        assert_eq!(detect_prompt_language("#!/bin/bash\necho hello"), Some("sh"));
        assert_eq!(detect_prompt_language("#!/usr/bin/env python3\nprint(1)"), Some("python"));
    }

    #[test]
    fn ordinary_prose_stays_plain() {
        assert_eq!(detect_prompt_language("Please explain why sudo is unnecessary here."), None);
        assert_eq!(detect_prompt_language("Write a short summary."), None);
    }
}
