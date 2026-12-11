# Custom themes

Altair Native and Vega GTK can load colour schemes written in the
**GtkSourceView style-scheme format** — the same format Pluma, Gedit, and every
other GtkSourceView editor uses. A scheme written for Pluma works here
unchanged.

## Where schemes live

```text
~/.local/share/altair/styles/*.xml     # Altair Native
~/.local/share/vega/styles/*.xml       # Vega GTK
```

The directories are separate on purpose: the two apps ship different built-in
palettes, so a scheme tuned for one is not automatically right for the other.

Create the directory if it does not exist:

```bash
mkdir -p ~/.local/share/altair/styles
```

In Settings, **Theme folder → Open** opens the directory, and
**New custom theme → Create** writes a starter file you can edit.

## How loading works

The app reads schemes through GtkSourceView's own `StyleSchemeManager`, with the
user directory prepended to the search path. That has three consequences worth
knowing:

- **No restart is needed to re-read a file**, but the theme dropdown is built
  when Settings opens, so reopen Settings to see a new scheme.
- **A file that fails to parse is skipped silently** and does not affect the
  other schemes.
- **A custom scheme can shadow a built-in one** by reusing its id, because the
  user directory is searched first.

## File format

A scheme is one XML file. The root element carries the id and display name:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<style-scheme id="my-theme" _name="My Theme" version="1.0">
  <author>you</author>
  <_description>What this theme is for.</_description>
  ...
</style-scheme>
```

- `id` is the stable identifier saved in settings. Keep it lowercase and
  hyphenated; changing it later orphans the saved selection.
- `_name` is what appears in the dropdown. The leading underscore marks it
  translatable, matching the GtkSourceView convention.

### Palette

Colours are declared once and referenced by name, so the palette can be changed
in one place:

```xml
  <color name="bg"      value="#1B1D23"/>
  <color name="fg"      value="#C8CCD4"/>
  <color name="heading" value="#E6E9EF"/>
  <color name="bold"    value="#FFFFFF"/>
  <color name="code"    value="#8CCF7E"/>
  <color name="codebg"  value="#22252D"/>
  <color name="link"    value="#67B0E8"/>
  <color name="dim"     value="#7A8487"/>
```

A `value` may also be a literal colour such as `#RRGGBB` or `rgb(...)`, but
naming them keeps the file readable.

### Style entries

Each `<style>` maps a GtkSourceView style name to a colour. The app reads this
specific set:

| Style name | Controls | Falls back to |
| --- | --- | --- |
| `text` | Chat background and default text colour | Adwaita |
| `selection` | Selection background | text colour |
| `def:heading` | `#`, `##`, `###` headings | body colour |
| `def:strong-emphasis` | `**bold**` | heading colour |
| `def:inline-code` | `` `inline code` `` | body colour |
| `def:preformatted-section` | Fenced code blocks | `def:inline-code` |
| `def:link-text` | Links and file-path chips | body colour |
| `def:comment` | Role labels, quotes, dim text | body colour |

```xml
  <style name="text"                     foreground="fg"      background="bg"/>
  <style name="selection"                background="codebg"/>
  <style name="def:heading"              foreground="heading"/>
  <style name="def:strong-emphasis"      foreground="bold"/>
  <style name="def:inline-code"          foreground="code"    background="codebg"/>
  <style name="def:preformatted-section" foreground="code"    background="codebg"/>
  <style name="def:link-text"            foreground="link"/>
  <style name="def:comment"              foreground="dim"/>
```

**Every entry is optional.** A scheme that defines only `text` gives you a
recoloured chat area with everything else inherited. You do not have to specify
the whole interface.

`text` is the one entry worth always setting: its `background` decides whether
the app treats the theme as light or dark, and therefore whether the window
chrome uses the light or dark Adwaita variant.

### Attributes

Each `<style>` accepts the standard GtkSourceView attributes:

| Attribute | Example | Effect |
| --- | --- | --- |
| `foreground` | `"fg"` | Text colour |
| `background` | `"bg"` | Background colour |
| `bold` | `"true"` | Bold |
| `italic` | `"true"` | Italic |
| `underline` | `"single"` | Underline |
| `strikethrough` | `"true"` | Strike through |
| `scale` | `"1.4"` | Relative size |

Only `foreground` and `background` are read for the chat area; the rest are
accepted and ignored so that a scheme copied from Pluma still loads.

## Complete example

A dark theme with a warm accent:

```xml
<?xml version="1.0" encoding="UTF-8"?>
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

Save it as `~/.local/share/altair/styles/ember.xml`, reopen Settings, and
**Ember** appears at the bottom of the Theme list.

## Using a Pluma scheme

Copy any file from Pluma's scheme directory:

```bash
cp /usr/share/gtksourceview-4/styles/solarized-dark.xml \
   ~/.local/share/altair/styles/
```

It loads as-is. Pluma schemes define far more styles than the table above —
syntax highlighting for C, Python, and so on — and the extra entries are simply
ignored. The chat area picks up `text`, `def:heading`, `def:strong-emphasis`,
and the rest of the mapped set.

## Troubleshooting

**The scheme does not appear.** Check that the file ends in `.xml`, sits
directly in the styles directory, and that the root element is
`<style-scheme>` with an `id`. A file with a syntax error is skipped silently.

**It appears but the colours are wrong.** Confirm the `<style>` names match the
table above. `def:strong-emphasis` is the bold entry, not `def:bold`.

**The window chrome fights the chat area.** Set `text`'s `background` to the
colour you actually want behind the text; the app derives light-versus-dark
from it.

**A built-in theme disappeared.** A custom scheme reused a built-in id, which
shadows it. Rename the custom scheme's `id`.
