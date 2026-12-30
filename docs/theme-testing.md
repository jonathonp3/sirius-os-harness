# Theme testing

The GTK harness apps use shared semantic themes for **Light**, **Dark**, and
**Golden Sand**. Each theme is defined once in
`crates/harness-gtk/src/theme.rs`; that definition drives both libadwaita color
tokens and the chat transcript palette.

Golden Sand currently preserves the legacy palette as an A/B baseline under the
new structural tokens. Light and Dark are the contrast-enforced themes while we
compare whether Golden Sand needs color changes.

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

The test screen renders a settings-style page and a real `ChatView` containing
headings, bold text, links, quoted text, inline code, fenced code, and a tool
card, plus a GtkSourceView composer preview:

```bash
cargo run -p harness-gtk --example theme_lab -- golden-sand
cargo run -p harness-gtk --example theme_lab -- light
cargo run -p harness-gtk --example theme_lab -- dark
```

Use the header dropdown to switch themes while the test screen is open. The
real apps use the same tokens:

- Light, Dark, and Golden Sand select the matching semantic theme.
- System follows the desktop light/dark preference and uses the matching
  semantic Light or Dark palette, updating live when the preference changes.
- The GtkSourceView composer uses GNOME Text Editor's Builder scheme for
  Light/System light and Builder Dark for Dark/System dark. It switches to
  shell syntax when the prompt looks like shell code. Golden Sand keeps its
  existing composer behavior and does not get Builder syntax highlighting.
- Chat shell fences use the Builder token palette. Other fence languages fall
  back to the theme's normal code color for now.
- Other built-in and custom themes keep their existing behavior.
- Vega's old fixed-white settings and popover CSS is replaced by token-based
  widget styling, so settings follows the selected theme.

Run the automated readability checks with:

```bash
cargo test -p harness-gtk theme::tests
```

The test enforces WCAG contrast targets for Light and Dark across window, view,
card, header, accent, heading, bold, link, role, code, and inline-code colors.
It also checks that Light/Dark prompts, inline code, and code blocks have no
background shade. Separate tests cover fence language detection, shell token
roles, and the Builder scheme XML. A test pins the legacy Golden Sand values so
the comparison build cannot silently drift.
