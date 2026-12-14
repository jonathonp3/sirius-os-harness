//! Detect file and directory paths in agent output.
//!
//! The agent names files in several ways: a bare absolute path, a `~/` path, or
//! a path relative to the workspace. Photocraft writes to `~/Pictures`, so
//! absolute and home-relative forms matter as much as workspace-relative ones.

/// Extensions treated as files. A path without one is assumed to be a
/// directory, which is how `~/Documents` and `~/Pictures` are recognised.
const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "tif", "tiff", "pdf", "txt", "md", "csv",
    "json", "yaml", "yml", "log", "mp4", "webm", "mp3", "wav", "zip", "gz", "tar", "rs", "py",
    "ts", "tsx", "js", "jsx", "sh", "toml", "ini", "cfg", "html", "css",
];

/// One path found in a piece of text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathHit {
    pub path: String,
    /// Character offset of the path within the searched text.
    pub offset: usize,
    /// Character length of the path.
    pub length: usize,
}

/// True when the path names a file rather than a directory.
pub fn is_file_path(path: &str) -> bool {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext)),
        _ => false,
    }
}

/// True when the path names an image that a viewer can open.
pub fn is_image_path(path: &str) -> bool {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tif" | "tiff"
            )
        }
        _ => false,
    }
}

/// Characters that may not appear inside a bare path.
fn is_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '[' | ']' | ',' | ';' | ':'
        )
}

/// Find every path mentioned in `text`, in order, without duplicates.
///
/// A candidate must start with `~/` or `/` and be preceded by the start of the
/// text, whitespace, or an opening quote or bracket. Trailing sentence
/// punctuation is trimmed so `~/Pictures/x.png.` yields the path alone.
pub fn find_paths(text: &str) -> Vec<PathHit> {
    let chars: Vec<char> = text.chars().collect();
    let mut hits: Vec<PathHit> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut index = 0usize;

    while index < chars.len() {
        let starts =
            chars[index] == '/' || (chars[index] == '~' && chars.get(index + 1) == Some(&'/'));
        // A path must not be glued to a word, so `and/or` and `https://` are
        // rejected: the character before must be a boundary or an opener.
        let preceded_ok = index == 0
            || is_boundary(chars[index - 1])
            || matches!(chars[index - 1], '"' | '\'' | '`' | '(' | '[');
        // Reject anything inside a URL: scan back over the current token and
        // bail if it contains a scheme separator.
        // Look back from the character *before* the candidate, so a URL whose
        // second slash starts the match is still recognised as a URL.
        let scan_from = index.saturating_sub(1);
        let token_start = (0..scan_from)
            .rev()
            .find(|&i| is_boundary(chars[i]))
            .map(|i| i + 1)
            .unwrap_or(0);
        let in_url = chars[token_start..index]
            .windows(3)
            .any(|w| w == [':', '/', '/'])
            || chars[token_start..index].contains(&':');
        if !starts || !preceded_ok || in_url {
            index += 1;
            continue;
        }

        let mut end = index;
        while end < chars.len() && !is_boundary(chars[end]) {
            end += 1;
        }
        // Trim trailing punctuation that belongs to the sentence, not the path.
        while end > index
            && matches!(
                chars[end - 1],
                '.' | ',' | ';' | ':' | ')' | ']' | '}' | '!' | '?'
            )
        {
            // Keep a trailing dot only when it is part of a real extension.
            if chars[end - 1] == '.' && is_file_path(&chars[index..end].iter().collect::<String>())
            {
                break;
            }
            end -= 1;
        }

        if end > index {
            let path: String = chars[index..end].iter().collect();
            let looks_like_path =
                path.starts_with("~/") || path.starts_with('/') || path.contains('/');
            if looks_like_path && !seen.contains(&path) {
                seen.push(path.clone());
                hits.push(PathHit {
                    path,
                    offset: index,
                    length: end - index,
                });
            }
            index = end;
            continue;
        }
        index += 1;
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::{find_paths, is_file_path, is_image_path};

    fn paths(text: &str) -> Vec<String> {
        find_paths(text).into_iter().map(|hit| hit.path).collect()
    }

    #[test]
    fn finds_home_and_absolute_files() {
        assert_eq!(
            paths("saved to ~/Pictures/icon.png"),
            vec!["~/Pictures/icon.png"]
        );
        assert_eq!(
            paths("wrote /tmp/render.jpg and done"),
            vec!["/tmp/render.jpg"]
        );
    }

    #[test]
    fn finds_directories() {
        assert_eq!(paths("look in `~/Documents`"), vec!["~/Documents"]);
        assert_eq!(paths("see ~/Pictures for the files"), vec!["~/Pictures"]);
    }

    #[test]
    fn trims_sentence_punctuation() {
        assert_eq!(
            paths("output: /home/u/Pictures/cat.webp."),
            vec!["/home/u/Pictures/cat.webp"]
        );
        assert_eq!(paths("(see ~/Documents)"), vec!["~/Documents"]);
    }

    #[test]
    fn ignores_prose_and_urls() {
        assert!(paths("and/or this").is_empty());
        assert!(paths("https://example.com/x.png").is_empty());
        assert!(paths("no paths here").is_empty());
    }

    #[test]
    fn deduplicates_repeated_paths() {
        assert_eq!(paths("~/a.png and again ~/a.png"), vec!["~/a.png"]);
    }

    #[test]
    fn classifies_files_and_images() {
        assert!(is_file_path("~/Pictures/icon.png"));
        assert!(!is_file_path("~/Documents"));
        assert!(is_image_path("~/Pictures/icon.PNG"));
        assert!(!is_image_path("~/notes.md"));
    }
}
