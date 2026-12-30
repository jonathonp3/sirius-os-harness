# Theme testing

The GTK harness apps use shared semantic themes for **Light**, **Dark**, and
**Golden Sand**. Each theme is defined once in
`crates/harness-gtk/src/theme.rs`; that definition drives both libadwaita color
tokens and the chat transcript palette.

Golden Sand currently preserves the legacy palette as an A/B baseline under the
new structural tokens. Light and Dark are the contrast-enforced themes while we
compare whether Golden Sand needs color changes.

For Light, Dark, and System:

- User-prompt text is green with no bubble background.
- Inline code is blue with no inline-code background.
- Fenced code blocks keep their separate background.

| Surface | Light | Dark |
| --- | --- | --- |
| Prompt text | `#2E7D32` | `#7CCF8A` |
| Prompt background | none | none |
| Inline code | `#2563EB` | `#79C0FF` |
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
- The GtkSourceView composer uses a dark scheme matching the app for dark
  themes and System dark, and Adwaita light for Light/System light. Golden Sand
  keeps its existing composer behavior.
- Other built-in and custom themes keep their existing behavior.
- Vega's old fixed-white settings and popover CSS is replaced by token-based
  widget styling, so settings follows the selected theme.

Run the automated readability checks with:

```bash
cargo test -p harness-gtk theme::tests
```

The test enforces WCAG contrast targets for Light and Dark across window, view,
card, header, accent, heading, bold, link, role, code, and inline-code colors.
It also checks that Light/Dark prompts and inline code have no background shade
and that fenced code blocks remain distinct. A separate test pins the legacy
Golden Sand values so the comparison build cannot silently drift.
