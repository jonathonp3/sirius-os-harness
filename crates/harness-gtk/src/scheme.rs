//! Load custom colour schemes written in the GtkSourceView style-scheme format.
//!
//! This is the same format Pluma uses for its colour schemes: an XML file with
//! a `<style-scheme>` root, a palette of `<color>` entries, and a set of
//! `<style>` entries that reference those colours by name. Reusing the format
//! means a scheme written for Pluma, Gedit, or any other GtkSourceView editor
//! can be dropped in unchanged.
//!
//! The files live in `~/.local/share/<app>/styles/`, and are read through
//! GtkSourceView's own `StyleSchemeManager`, so no XML parsing is done here.
//! See `docs/custom-themes.md` for the authoring guide.

use std::path::{Path, PathBuf};

use sourceview5 as gsv;

/// The directory a given app reads its custom schemes from.
///
/// Kept per-app rather than shared so Altair and Vega can be themed
/// independently, matching how their built-in palettes already differ.
pub fn styles_dir(home: &Path, app: &str) -> PathBuf {
    home.join(".local/share").join(app).join("styles")
}

/// A scheme discovered on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomScheme {
    /// The `id` attribute from the file, used as the saved setting value.
    pub id: String,
    /// The human-readable `_name`, shown in the settings dropdown.
    pub name: String,
    /// Where the file lives, so the UI can offer to reveal it.
    pub path: PathBuf,
}

/// Build a manager that searches the built-in scheme directories plus `dir`.
///
/// `prepend_search_path` puts the user's directory first, so a custom scheme
/// can deliberately shadow a built-in one with the same id.
fn manager_for(dir: &Path) -> gsv::StyleSchemeManager {
    let manager = gsv::StyleSchemeManager::new();
    manager.prepend_search_path(&dir.to_string_lossy());
    manager
}

/// List the schemes found in `dir`, sorted by display name.
///
/// A missing directory is not an error: it just means no custom schemes yet.
/// Files that fail to parse are skipped by GtkSourceView itself, so a broken
/// scheme cannot stop the others from loading.
pub fn list_schemes(dir: &Path) -> Vec<CustomScheme> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let manager = manager_for(dir);
    manager.force_rescan();

    let mut found: Vec<CustomScheme> = Vec::new();
    for id in manager.scheme_ids() {
        let Some(scheme) = manager.scheme(&id) else {
            continue;
        };
        // Only report schemes that actually came from the user's directory;
        // the manager also returns every built-in scheme.
        let Some(filename) = scheme.filename() else {
            continue;
        };
        let path = PathBuf::from(filename.to_string());
        if !path.starts_with(dir) {
            continue;
        }
        found.push(CustomScheme {
            id: scheme.id().to_string(),
            name: scheme.name().to_string(),
            path,
        });
    }
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

/// Look up one scheme by id, restricted to `dir`.
pub fn find_scheme(dir: &Path, id: &str) -> Option<CustomScheme> {
    list_schemes(dir).into_iter().find(|scheme| scheme.id == id)
}

/// The colours a scheme contributes to the chat renderer.
///
/// Every field is optional: a scheme only has to define the styles it cares
/// about, and anything missing falls back to the app's own palette. That keeps
/// a minimal scheme useful instead of forcing the author to specify all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemeColors {
    pub text_fg: Option<String>,
    pub text_bg: Option<String>,
    pub heading_fg: Option<String>,
    pub bold_fg: Option<String>,
    pub code_fg: Option<String>,
    pub code_bg: Option<String>,
    pub inline_fg: Option<String>,
    pub inline_bg: Option<String>,
    pub link_fg: Option<String>,
    pub role_fg: Option<String>,
    pub quote_fg: Option<String>,
    pub selection_bg: Option<String>,
}

#[derive(Clone, Copy)]
enum Want {
    Foreground,
    Background,
}

/// Read the style entries of a scheme into a flat set of colours.
///
/// GtkSourceView exposes a scheme's styles by their GtkSourceView style name,
/// not by the app's own tag names, so the mapping happens here: `def:heading`
/// becomes `heading_fg`, `def:strong-emphasis` becomes `bold_fg`, and so on.
/// That mapping is what makes a Pluma scheme usable as an app theme.
pub fn scheme_colors(dir: &Path, id: &str) -> Option<SchemeColors> {
    let manager = manager_for(dir);
    let scheme = manager.scheme(id)?;

    let get = |style_name: &str, want: Want| -> Option<String> {
        let style = scheme.style(style_name)?;
        let value = match want {
            Want::Foreground => style.foreground(),
            Want::Background => style.background(),
        }?;
        let text = value.to_string();
        // A transparent colour means "unset", not "black".
        if text.is_empty() || text.replace(' ', "").contains("rgba(0,0,0,0)") {
            return None;
        }
        Some(text)
    };

    let mut colors = SchemeColors {
        text_fg: get("text", Want::Foreground),
        text_bg: get("text", Want::Background),
        heading_fg: get("def:heading", Want::Foreground),
        bold_fg: get("def:strong-emphasis", Want::Foreground),
        code_fg: get("def:inline-code", Want::Foreground),
        code_bg: get("def:inline-code", Want::Background),
        inline_fg: get("def:inline-code", Want::Foreground),
        inline_bg: get("def:inline-code", Want::Background),
        link_fg: get("def:link-text", Want::Foreground),
        role_fg: get("def:comment", Want::Foreground),
        quote_fg: get("def:comment", Want::Foreground),
        selection_bg: get("selection", Want::Background),
    };

    // `def:preformatted-section` is the closest GtkSourceView equivalent of a
    // fenced code block, so prefer it for the block background when present.
    if let Some(bg) = get("def:preformatted-section", Want::Background) {
        colors.code_bg = Some(bg);
    }
    if let Some(fg) = get("def:preformatted-section", Want::Foreground) {
        colors.code_fg = Some(fg);
    }

    Some(colors)
}

/// Whether a scheme is dark, judged by the luminance of its text background.
///
/// The app uses this to pick the Adwaita colour scheme, so the window chrome
/// matches the chat area instead of fighting it.
pub fn is_dark(dir: &Path, id: &str) -> bool {
    let Some(colors) = scheme_colors(dir, id) else {
        return false;
    };
    let Some(bg) = colors.text_bg else {
        return false;
    };
    luminance(&bg).map(|value| value < 0.5).unwrap_or(false)
}

/// Relative luminance of a `#RRGGBB` string, or `None` if it is not one.
fn luminance(color: &str) -> Option<f64> {
    let hex = color.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel = |range: std::ops::Range<usize>| -> Option<f64> {
        u8::from_str_radix(&hex[range], 16).ok().map(|value| {
            let c = value as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    };
    let r = channel(0..2)?;
    let g = channel(2..4)?;
    let b = channel(4..6)?;
    Some(0.2126 * r + 0.7152 * g + 0.0722 * b)
}

/// Write a starter scheme so a new author has something that already loads.
///
/// Returns the path written. Refuses to overwrite an existing file.
pub fn write_starter_scheme(dir: &Path, id: &str, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{id}.xml"));
    if path.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", path.display()),
        ));
    }
    let body = format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<style-scheme id="{id}" _name="{name}" version="1.0">
  <author>you</author>
  <_description>A custom Sirius Harness theme.</_description>

  <!-- Palette. Reference these by name below. -->
  <color name="bg"      value="#1B1D23"/>
  <color name="fg"      value="#C8CCD4"/>
  <color name="heading" value="#E6E9EF"/>
  <color name="bold"    value="#FFFFFF"/>
  <color name="code"    value="#8CCF7E"/>
  <color name="codebg"  value="#22252D"/>
  <color name="link"    value="#67B0E8"/>
  <color name="dim"     value="#7A8487"/>

  <!-- Chat body. `text` sets the background and default colour. -->
  <style name="text"                     foreground="fg"      background="bg"/>
  <style name="selection"                background="codebg"/>

  <!-- Markdown. These names are what the app maps onto its own tags. -->
  <style name="def:heading"              foreground="heading"/>
  <style name="def:strong-emphasis"      foreground="bold"/>
  <style name="def:inline-code"          foreground="code"    background="codebg"/>
  <style name="def:preformatted-section" foreground="code"    background="codebg"/>
  <style name="def:link-text"            foreground="link"/>
  <style name="def:comment"              foreground="dim"/>
</style-scheme>
"##
    );
    std::fs::write(&path, body)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("harness-scheme-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn luminance_orders_light_and_dark() {
        assert!(luminance("#FFFFFF").unwrap() > 0.9);
        assert!(luminance("#000000").unwrap() < 0.01);
        assert!(luminance("#1B1D23").unwrap() < 0.05);
        assert!(luminance("#FDF6E3").unwrap() > 0.8);
    }

    #[test]
    fn luminance_rejects_non_hex() {
        assert!(luminance("rgba(0,0,0,0)").is_none());
        assert!(luminance("#FFF").is_none());
        assert!(luminance("not a colour").is_none());
    }

    #[test]
    fn missing_directory_lists_nothing() {
        let dir = std::env::temp_dir().join("harness-scheme-does-not-exist");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list_schemes(&dir).is_empty());
    }

    #[test]
    fn starter_scheme_is_written_once() {
        let dir = temp_dir("starter");
        let path = write_starter_scheme(&dir, "my-theme", "My Theme").unwrap();
        assert!(path.exists());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#"id="my-theme""#));
        assert!(text.contains(r#"_name="My Theme""#));
        // A second call must not clobber the author's work.
        assert!(write_starter_scheme(&dir, "my-theme", "My Theme").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn styles_dir_is_per_app() {
        let home = Path::new("/home/example");
        assert_eq!(
            styles_dir(home, "altair"),
            Path::new("/home/example/.local/share/altair/styles")
        );
        assert_ne!(styles_dir(home, "altair"), styles_dir(home, "vega"));
    }
}
