# Theme testing

The GTK harness apps use shared semantic themes for **Light**, **Dark**,
**Golden Sand**, **Cobalt Light**, and **Cobalt Dark**. Each theme is defined
once in `crates/harness-gtk/src/theme.rs`; that definition drives both
libadwaita color tokens and the chat transcript palette.

Light, Dark, Cobalt Light, and Cobalt Dark are the contrast-enforced themes.
Golden Sand keeps its legacy window and chat surface colors while moving to
plain, high-contrast code text.

For Light, Dark, and System:

- User-prompt text uses Builder's normal text color with no bubble background.
- Inline code uses Builder's blue with no inline-code background.
- Fenced shell code blocks use Builder syntax colors with no code background.

| Surface | Light | Dark |
| --- | --- | --- |
| Prompt text | `#4D4E53` | `#BABDB6` |
| Prompt background | none | none |
| Inline code | `#0077AA` | `#729FCF` |
| Inline-code background | none | none |

Golden Sand and the two Cobalt themes deliberately avoid full syntax
highlighting. Their plain text colors are easier to read than the corresponding
syntax colors, and all prompt/code background shading is removed:

| Surface | Golden Sand | Cobalt Light | Cobalt Dark |
| --- | --- | --- | --- |
| Prompt text | `#586E75` | `#20282E` | `#FFFFFF` |
| Prompt background | none | none | none |
| Inline code | `#586E75` | `#20282E` | `#FFFFFF` |
| Inline-code background | none | none | none |
| Code block | `#586E75` | `#20282E` | `#FFFFFF` |
| Code-block background | none | none | none |

The Golden Sand composer uses the bundled custom
`Solarized Light (Golden Sand)` scheme. Cobalt Light and Cobalt Dark use the
GtkSourceView `cobalt-light` and `cobalt` schemes that ship with GNOME Text
Editor. Syntax highlighting is off for all three; only their text/background
colors apply.

Markdown structure uses tuned theme colors:

| Theme | Heading | Ordered/unordered list marker |
| --- | --- | --- |
| Golden Sand | `#B58900` | `#CB4B16` |
| Cobalt Light | `#008A04` | `#D64000` |
| Cobalt Dark | `#6FCF97` | `#FF6B6B` |

Ordered lists such as `1. Reset…` and `2. Or reset selectively:` are parsed and
their number markers are colored instead of being flattened into prose.
Builder Light/Dark also use red list markers (`#D64000` / `#FF6B6B`) without
changing their heading colors. Cobalt Dark’s heading green is deliberately
between the brighter original scheme green and the light theme, rather than
the original neon `#80FFBB`.

Chat messages also use bold numbered steps (`**1. Reset…**`). Those bold
numbers now use the same red marker colors in Builder Light/Dark and Cobalt;
Golden Sand leaves them as ordinary bold text. For Cobalt only, shell comments
inside fenced code blocks use the green marker color
(`#008A04` light / `#6FCF97` dark) while all other code text stays plain.
Golden Sand code comments remain plain.

The test screen renders a settings-style page and a real `ChatView` containing
headings, bold text, links, quoted text, inline code, fenced code, and a tool
card, plus a GtkSourceView composer preview:

```bash
cargo run -p harness-gtk --example theme_lab -- golden-sand
cargo run -p harness-gtk --example theme_lab -- light
cargo run -p harness-gtk --example theme_lab -- dark
cargo run -p harness-gtk --example theme_lab -- cobalt-light
cargo run -p harness-gtk --example theme_lab -- cobalt-dark
```

To preview a specific Markdown file, set `THEME_LAB_MARKDOWN`:

```bash
THEME_LAB_MARKDOWN=/var/home/jonathon/theme-test.md \
  cargo run -p harness-gtk --example theme_lab -- cobalt-light
```

Use the header dropdown to switch themes while the test screen is open. The
real apps use the same tokens:

- Light, Dark, Golden Sand, Cobalt Light, and Cobalt Dark select their matching
  semantic theme.
- System follows the desktop light/dark preference and uses the matching
  semantic Light or Dark palette, updating live when the preference changes.
- The GtkSourceView composer uses GNOME Text Editor's Builder scheme for
  Light/System light and Builder Dark for Dark/System dark. It switches to
  shell syntax when the prompt looks like shell code.
- Golden Sand uses its bundled custom Solarized Light scheme; Cobalt Light/Dark
  use the shipped Cobalt Light/Dark schemes. Cobalt turns on comment coloring
  only; Golden Sand keeps its composer syntax off.
- Chat shell fences use the Builder token palette. Other fence languages fall
  back to the theme's normal code color for now.
- Other built-in and custom themes keep their existing behavior.
- Vega's old fixed-white settings and popover CSS is replaced by token-based
  widget styling, so settings follows the selected theme.

Run the automated readability checks with:

```bash
cargo test -p harness-gtk theme::tests
```

The test enforces WCAG contrast targets for Light, Dark, Cobalt Light, and
Cobalt Dark across window, view, card, header, accent, heading, bold, link,
role, code, and inline-code colors. It checks that every focus/plain-code
theme's prompts, inline code, and code blocks have no background shade, and
that only Light/Dark enable Builder syntax. Separate tests cover fence language
detection, shell token roles, ordered-list and bold-number parsing, the
Cobalt/Golden Sand Markdown colors, and the bundled Builder, Golden Sand, and
Cobalt scheme XML.
