---
name: theme-builder
display-name: Theme Builder
description: Use only for an app-level colour theme inside Altair, Vega, Deneb, or Lyra — GtkSourceView XML or the apps' Electron CSS. Not for system GTK4/libadwaita themes such as Adwaita, Catppuccin GTK, Rosé Pine GTK, Vague GTK, or Gradient-blue.
---

# Theme Builder

Turns a description like "warm dark theme with amber accents" into an installed
theme the user can pick from the app's Theme list.

This skill covers the apps' **own** theme files only. A system GTK4/libadwaita
theme uses a different format and target; do not use this skill for that.

## Pick the target

Each app reads its own directory in its own format. Ask which app if it is not
obvious; if the user says "all of them", build the pair of formats below.

| App | Format | Directory | Selected by |
| --- | --- | --- | --- |
| **Altair** (GTK) | GtkSourceView XML | `~/.local/share/altair/styles/` | XML `id` attribute |
| **Vega** (GTK) | GtkSourceView XML | `~/.local/share/vega/styles/` | XML `id` attribute |
| **Deneb** (Electron) | CSS | `~/.config/deneb/themes/` | filename |
| **Lyra** (Electron) | CSS | `~/.config/lyra/themes/` | filename |

The GTK and Electron formats are **not** interchangeable. Do not write CSS into
a GTK directory or XML into an Electron one.

## Step 1 — Turn the description into a palette

Every theme needs the same seven roles. Pick concrete hex values; do not leave
any implied.

| Role | Purpose | Typical relationship |
| --- | --- | --- |
| background | chat area | darkest (dark theme) or lightest (light theme) |
| surface | panels, cards, inputs | one step lighter/darker than background |
| border | dividers, input outlines | one step from surface |
| foreground | body text | high contrast against background |
| muted | labels, timestamps, quotes | ~60% of the foreground's contrast |
| accent | links, inline code, focus | saturated, hue from the description |
| heading | headings, bold | brighter than foreground, same hue family |

**Contrast rule.** Body text must reach **4.5:1** against the background or it
is unreadable, which is the most common complaint after the fact. Check before
installing:

```bash
python3 - <<'EOF'
def lum(h):
    h = h.lstrip("#"); r, g, b = (int(h[i:i+2], 16)/255 for i in (0, 2, 4))
    f = lambda c: c/12.92 if c <= 0.03928 else ((c+0.055)/1.055)**2.4
    return 0.2126*f(r) + 0.7152*f(g) + 0.0722*f(b)
def ratio(a, b):
    la, lb = lum(a), lum(b); hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)
for label, fg, bg in [("body", "#C8CCD4", "#1B1D23")]:   # <- your values
    r = ratio(fg, bg)
    print(f"{label}: {r:.2f}:1 {'OK' if r >= 4.5 else 'TOO LOW'}")
EOF
```

## Step 2 — Write the file

Choose a lowercase hyphenated id from the user's description (`ember`,
`deep-ocean`, `solar-flare`). It becomes the theme's name in the dropdown.

### Electron (Deneb, Lyra) — CSS

The selector is `html[data-theme="custom-<filename>"]`, where `<filename>` is
the file's name **without** `.css`. A mismatch means the rules match nothing
and the theme appears to do nothing.

```css
/* Save as ~/.config/deneb/themes/ember.css  (or ~/.config/lyra/themes/) */
html[data-theme="custom-ember"] {
  color-scheme: dark;              /* or light */
  --scroll-thumb: #4a3b33;
  --scroll-track: #1a1614;
}

html[data-theme="custom-ember"] body,
html[data-theme="custom-ember"] .shell,
html[data-theme="custom-ember"] .main,
html[data-theme="custom-ember"] .conversation {
  background: #1a1614;
  color: #d6ccc2;
}

html[data-theme="custom-ember"] .sidebar,
html[data-theme="custom-ember"] .settings-panel,
html[data-theme="custom-ember"] .files-panel,
html[data-theme="custom-ember"] .images-panel,
html[data-theme="custom-ember"] .tools-panel {
  background: #241e1b;
  border-color: #3a2f29;
}

html[data-theme="custom-ember"] .topbar,
html[data-theme="custom-ember"] .composer,
html[data-theme="custom-ember"] .message,
html[data-theme="custom-ember"] .workspace-tabs,
html[data-theme="custom-ember"] .tool-entry,
html[data-theme="custom-ember"] .file-preview,
html[data-theme="custom-ember"] .file-editor {
  background: #241e1b;
  border-color: #3a2f29;
}

html[data-theme="custom-ember"] .muted,
html[data-theme="custom-ember"] .session-meta,
html[data-theme="custom-ember"] .role,
html[data-theme="custom-ember"] .setting-note { color: #8a7f76; }

html[data-theme="custom-ember"] button {
  background: #2e2622; border-color: #4a3b33; color: #d6ccc2;
}
html[data-theme="custom-ember"] button:hover { background: #3a2f29; }

html[data-theme="custom-ember"] textarea,
html[data-theme="custom-ember"] select,
html[data-theme="custom-ember"] .profile-select,
html[data-theme="custom-ember"] .session-search {
  background: #1a1614; color: #d6ccc2; border-color: #4a3b33;
}

html[data-theme="custom-ember"] .markdown pre,
html[data-theme="custom-ember"] .diff-view,
html[data-theme="custom-ember"] pre {
  background: #12100e; border-color: #3a2f29; color: #d6ccc2;
}

html[data-theme="custom-ember"] .markdown a { color: #e8a87c; }

html[data-theme="custom-ember"] .session-row:hover,
html[data-theme="custom-ember"] .session-row.active,
html[data-theme="custom-ember"] .provider.active {
  background: #2e2622; border-color: #4a3b33;
}
```

Every rule is optional; anything omitted keeps the built-in dark styling. The
`background` on the `body` group is what decides light vs dark window chrome.

### GTK (Altair, Vega) — GtkSourceView XML

This is the format Pluma uses. The `id` attribute is what the app stores and
what the dropdown value is built from, so make it match the filename anyway.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!-- Save as ~/.local/share/altair/styles/ember.xml (or .../vega/styles/) -->
<style-scheme id="ember" _name="Ember" version="1.0">
  <author>you</author>
  <_description>Dark with a warm accent.</_description>

  <color name="bg"      value="#1A1614"/>
  <color name="fg"      value="#D6CCC2"/>
  <color name="heading" value="#F5EBE0"/>
  <color name="bold"    value="#FFFFFF"/>
  <color name="accent"  value="#E8A87C"/>
  <color name="codebg"  value="#241E1B"/>
  <color name="dim"     value="#8A7F76"/>

  <style name="text"                     foreground="fg"     background="bg"/>
  <style name="selection"                background="accent"/>
  <style name="def:heading"              foreground="heading"/>
  <style name="def:strong-emphasis"      foreground="bold"/>
  <style name="def:inline-code"          foreground="accent" background="codebg"/>
  <style name="def:preformatted-section" foreground="accent" background="codebg"/>
  <style name="def:link-text"            foreground="accent"/>
  <style name="def:comment"              foreground="dim"/>
</style-scheme>
```

Style names are GtkSourceView's, not the app's. The ones that matter:

| Style name | Controls |
| --- | --- |
| `text` | chat background + default text (its `background` sets light/dark) |
| `selection` | selection background |
| `def:heading` | `#`/`##`/`###` |
| `def:strong-emphasis` | `**bold**` — not `def:bold` |
| `def:inline-code` | `` `code` `` |
| `def:preformatted-section` | fenced code blocks |
| `def:link-text` | links and file-path chips |
| `def:comment` | role labels, quotes, dim text |

## Step 3 — Install

**Electron apps run with their workspace set to `$HOME`, so a relative path
works.** Use `write_file` with a path relative to home:

```text
write_file path=".config/deneb/themes/ember.css" content="<css>"
```

**GTK apps use a workspace that is usually a subdirectory of home**, so their
theme directory is *outside* the workspace. `write_file` will refuse with
`path escapes the workspace`. Use `bash` instead:

```bash
mkdir -p ~/.local/share/altair/styles && cat > ~/.local/share/altair/styles/ember.xml <<'THEME'
<the xml>
THEME
```

If the policy does not allow shell either, do not improvise: print the finished
file and give the user the exact path to save it to.

## Step 4 — Verify before reporting success

Reading the file back is not enough; check the thing that actually breaks.

**Electron** — the selector must match the filename:

```bash
id=$(basename ~/.config/deneb/themes/ember.css .css)
grep -c "html\[data-theme=\"custom-$id\"\]" ~/.config/deneb/themes/ember.css
```

Must be at least 1. If it is 0, the theme will load and do nothing.

**GTK** — the XML must parse and the id must be what the dropdown will show:

```bash
python3 - <<'EOF'
import xml.etree.ElementTree as ET, os
p = os.path.expanduser("~/.local/share/altair/styles/ember.xml")
root = ET.parse(p).getroot()
print("root:", root.tag, "| id:", root.get("id"), "| name:", root.get("_name"))
print("styles:", len(root.findall("style")))
EOF
```

`root.tag` must be `style-scheme`, and `id` must be present. A file that fails
to parse is skipped silently by the app, so a syntax error looks exactly like a
theme that was never installed.

## Step 5 — Tell the user

State the app, the theme name, and that it appears under the **Custom** section
of the Theme list in Settings. Settings must be **reopened** for the list to be
rebuilt — a theme added while Settings is open does not appear until then.

## Gotchas

- **Filename vs id.** Electron keys off the filename; GTK keys off the XML `id`
  attribute. Mismatching them in GTK is harmless, in Electron it is fatal.
- **Specificity.** Electron's built-in rules are also
  `html[data-theme="…"]` selectors, so keep the full prefix on every rule or a
  built-in will win.
- **Unreadable user text.** If the user reports grey-on-grey, it is almost
  always body text below 4.5:1, or a rule that lost its `html[data-theme]`
  prefix. Re-check contrast rather than lightening text blindly.
- **Wrong directory.** Deneb reads `~/.config/deneb/themes`, not the legacy
  `~/.config/altair`. Writing to `altair` installs a theme the app never sees.
- **Do not edit the app's source** to add a theme. These directories are the
  supported path and require no rebuild.

## Worked example

> "Make me a light theme for Lyra, paper-like, with muted blue links."

1. Roles: background `#FAF8F3`, surface `#FFFFFF`, border `#DDD6C8`,
   foreground `#2A2723`, muted `#7A7266`, accent `#3B6EA5`, heading `#1A1815`.
2. Contrast check: `#2A2723` on `#FAF8F3` = 13.4:1 — passes.
3. Filename `paper.css` → selector `html[data-theme="custom-paper"]`,
   `color-scheme: light`.
4. Install with `write_file path=".config/lyra/themes/paper.css"`.
5. Verify: the selector count is ≥ 1.
6. Report: Lyra → Settings → Theme → **Custom → paper**.
