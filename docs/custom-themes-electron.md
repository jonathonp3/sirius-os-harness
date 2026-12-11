# Custom themes for Deneb and Lyra

Deneb Electron and Lyra Electron load themes from plain CSS files. This is a
different format from the GTK apps (see [custom-themes.md](custom-themes.md),
which uses GtkSourceView XML) because the Electron apps render HTML.

**This document is written to be handed to an agent or a web chat.** The
template at the end is complete: paste it, change the colour values, save it,
and the theme works.

## Where themes live

```text
~/.config/deneb/themes/*.css     # Deneb Electron
~/.config/lyra/themes/*.css      # Lyra Electron
```

Create the directory if it does not exist:

```bash
mkdir -p ~/.config/deneb/themes
```

The filename becomes the theme's name in the dropdown: `ember.css` appears as
**ember**, and `solar-flare.css` appears as **solar flare**. Reopen Settings to
pick up a newly added file.

## How it works

A theme is a stylesheet that targets one attribute selector:

```css
html[data-theme="custom-ember"] { ... }
```

The app sets `data-theme` on the `<html>` element. For a built-in theme the
value is the theme id (`nord`, `dracula`); for a custom theme it is
`custom-` followed by the filename without `.css`. That means a custom theme
participates in exactly the same cascade as a built-in one — it can override
anything the built-in rules set, and nothing outside the document is reachable.

Two consequences worth knowing:

- **Specificity matters.** The built-in rules are also `html[data-theme="…"]`
  selectors, so a custom theme wins only where it is at least as specific.
  Always include the `html[data-theme="custom-<id>"]` prefix.
- **Only what you set changes.** Anything you leave out keeps the built-in
  dark styling, so a partial theme is valid. Start with the background and text
  colours and add more as needed.

## The variables

Two custom properties drive the scrollbar and are worth setting:

| Variable | Purpose |
| --- | --- |
| `--scroll-thumb` | Scrollbar handle colour |
| `--scroll-track` | Scrollbar trough colour |

## Element reference

The selectors that cover the visible surface. Group them as shown — the
built-in themes do, and it keeps the file short.

| Group | Selectors | What it colours |
| --- | --- | --- |
| Page | `body`, `.shell`, `.main`, `.conversation` | App background, chat text |
| Side panels | `.sidebar`, `.settings-panel`, `.files-panel`, `.images-panel`, `.tools-panel` | Left and right panels |
| Bars and cards | `.topbar`, `.composer`, `.message`, `.workspace-tabs`, `.tool-entry`, `.file-preview`, `.file-editor` | Input, messages, tool output |
| Muted text | `.muted`, `.session-meta`, `.role`, `.setting-note` | Secondary labels |
| Controls | `button`, `textarea`, `select`, `.profile-select` | Buttons and inputs |
| Code | `.markdown pre`, `.diff-view`, `pre` | Fenced code and diffs |
| Links | `.markdown a` | Links in a reply |

## Template

Copy this whole block into `~/.config/deneb/themes/ember.css`. It is a
complete, valid theme — change the hex values and save.

```css
/*
 * Ember — a custom theme for Deneb / Lyra.
 *
 * The selector must be html[data-theme="custom-<filename>"], where <filename>
 * is this file's name without the .css extension.
 */

html[data-theme="custom-ember"] {
  color-scheme: dark;

  /* Scrollbar colours. */
  --scroll-thumb: #4a3b33;
  --scroll-track: #1a1614;
}

/* Page background and chat text. */
html[data-theme="custom-ember"] body,
html[data-theme="custom-ember"] .shell,
html[data-theme="custom-ember"] .main,
html[data-theme="custom-ember"] .conversation {
  background: #1a1614;
  color: #d6ccc2;
}

/* Side panels. */
html[data-theme="custom-ember"] .sidebar,
html[data-theme="custom-ember"] .settings-panel,
html[data-theme="custom-ember"] .files-panel,
html[data-theme="custom-ember"] .images-panel,
html[data-theme="custom-ember"] .tools-panel {
  background: #241e1b;
  border-color: #3a2f29;
}

/* Bars, messages, and tool output. */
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

/* Secondary text. */
html[data-theme="custom-ember"] .muted,
html[data-theme="custom-ember"] .session-meta,
html[data-theme="custom-ember"] .role,
html[data-theme="custom-ember"] .setting-note {
  color: #8a7f76;
}

/* Buttons and inputs. */
html[data-theme="custom-ember"] button {
  background: #2e2622;
  border-color: #4a3b33;
  color: #d6ccc2;
}
html[data-theme="custom-ember"] button:hover {
  background: #3a2f29;
}
html[data-theme="custom-ember"] textarea,
html[data-theme="custom-ember"] select,
html[data-theme="custom-ember"] .profile-select,
html[data-theme="custom-ember"] .session-search {
  background: #1a1614;
  color: #d6ccc2;
  border-color: #4a3b33;
}

/* Code blocks and diffs. */
html[data-theme="custom-ember"] .markdown pre,
html[data-theme="custom-ember"] .diff-view,
html[data-theme="custom-ember"] pre {
  background: #12100e;
  border-color: #3a2f29;
  color: #d6ccc2;
}

/* Links. */
html[data-theme="custom-ember"] .markdown a {
  color: #e8a87c;
}

/* Active and hovered rows. */
html[data-theme="custom-ember"] .session-row:hover,
html[data-theme="custom-ember"] .session-row.active,
html[data-theme="custom-ember"] .provider.active {
  background: #2e2622;
  border-color: #4a3b33;
}
```

## Instructions for an agent

If you are an agent asked to create a theme, do exactly this:

1. Ask for, or choose, a palette: a background, a surface (panels), a border,
   a foreground (text), a muted foreground, and an accent.
2. Copy the template above.
3. Replace every `custom-ember` with `custom-<the requested name>`.
4. Replace the six hex values consistently: `#1a1614` is the background,
   `#241e1b` the surface, `#3a2f29` the border, `#d6ccc2` the foreground,
   `#8a7f76` the muted foreground, `#e8a87c` the accent.
5. Write the file to `~/.config/deneb/themes/<name>.css` (or `lyra`).
6. Tell the user to reopen Settings and pick the theme from the **Custom**
   group in the Theme dropdown.

Do not invent new selectors. The ones above are the ones that exist; a
selector that matches nothing is silently ignored, which makes a broken theme
look like a working one.

## Troubleshooting

**The theme does not appear in the dropdown.** Check the file ends in `.css`,
sits directly in the themes directory, and that Settings was reopened.

**It appears but nothing changes.** The selector is wrong. It must be
`html[data-theme="custom-<filename>"]`, matching the filename exactly — a
mismatch means the rules apply to nothing.

**Only some colours change.** That is expected for a partial theme; anything
not overridden keeps the built-in dark styling.

**The scrollbar vanished.** Setting `--scroll-thumb` to `transparent` hides it.
Give it a visible colour.
