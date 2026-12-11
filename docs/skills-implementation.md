# How skills are implemented

Reference for anyone (human or agent) picking this up cold. Describes what a
skill is, how it reaches the model, how it is discovered, and where the sharp
edges are.

Read [skills.md](skills.md) for the user-facing list of current skills. This
document is about the machinery.

## What a skill is

A skill is a directory containing one `SKILL.md`:

```text
<skills-root>/theme-builder/SKILL.md
```

The **directory name is the skill name** the model asks for. The file is plain
Markdown and is handed to the model verbatim when it is loaded.

Nothing else is required: no manifest entry, no registration, no code change.

## Lifecycle at a glance

```text
SKILL.md on disk
   │
   ├─ load_skills()          ← scans roots, parses frontmatter
   │     └─ skill_visible()  ← capability profile filter
   │           └─ disabled?  ← Settings filter
   │                 └─ name + description injected into the system prompt
   │
   └─ skill tool (on demand) ← reads the full SKILL.md body
```

The model therefore only ever sees **`name` + `description`** until it decides
to load one. That is why the description carries the trigger condition.

## Where skills are read from

`load_skills` in `crates/harness-engine/src/agent.rs` scans two roots, in order:

| Root | Scope |
| --- | --- |
| `~/.config/sirius-harness/skills/` | every app (the normal location) |
| `<workspace>/.localharness/skills/` | one workspace |

Both come from `config_root()` / the workspace path in
`crates/harness-engine/src/paths.rs`. `CONFIG_NAMESPACE` is the single
constant `"sirius-harness"`, so **Altair, Vega, Deneb and Lyra all read the same
directory**. A skill installed once is available to all four.

The `skill` tool uses the same two roots, so a skill that appears in the prompt
is always loadable.

## Frontmatter

Only two fields are read, and only from the **first 20 lines**:

```markdown
---
name: theme-builder
display-name: Theme Builder
description: Use when the user wants a custom colour theme for Altair, Vega, Deneb, or Lyra.
---
```

- `name` — **required**. If it is empty the skill is skipped entirely.
- `description` — what the model uses to decide whether to load it.
- `display-name` — parsed by nothing today; the Settings list uses `name`.

Parsing is a line scan, not a real YAML parser: `line.strip_prefix("name:")`.
Values are not unquoted. Do not use `name: "foo"` — the quotes become part of
the name.

The scan stops at the first `---` seen after `name` is set.

## What the model is told

In `agent.rs`, the visible skills become a bulleted list in the system prompt:

```text
Skills: load a procedure with the `skill` tool when its description matches.
- planner-critic: Use after a design decision...
- theme-builder: Use when the user wants a custom colour theme...
```

Skills are sorted by name. The list is **only** name and description; the body
never enters the prompt until the skill is loaded.

Two prompt rules matter here:

- `If the user writes `@skill-name`, load that skill with the skill tool first.`
- `For journal/log/error tasks, load the `journal-check` skill ... before acting.`

## Loading a skill

`crates/harness-engine/src/tools.rs`, the `"skill"` arm:

1. The name must be ASCII alphanumeric plus `-` or `_`, or it is rejected with
   `invalid skill name`. No slashes, so a name cannot escape the root.
2. If the name is in the session's `disabled_skills`, it is refused with
   ``skill `x` is disabled in Settings``. The tool refuses even though the
   prompt would not have listed it.
3. `<root>/<name>/SKILL.md` is read from each root in order; first hit wins.
4. **Optional integrity check.** If `<root>/manifest.json` has
   `skills.<name>` as a hex SHA-256, the file's hash must match or the load
   fails with `skill manifest mismatch for x`. A skill with no manifest entry
   is loaded unchecked.
5. `journal-check` has an **embedded fallback**: if no file exists, a short
   built-in instruction is returned instead of an error.
6. Anything else: `unknown skill x`.

Manifest format (`~/.config/sirius-harness/skills/manifest.json`):

```json
{ "skills": { "journal-check": "fd3df5fdd63f71a508ba1b08be60e6128eb09e34422baa1bef61636fca2ef224" } }
```

Current code **only reads** this file; nothing in the engine writes it. An
existing file was created by an earlier build or by hand. Adding a skill
yourself simply leaves it unlisted, which means unverified rather than broken —
the check is per-skill, so an unlisted skill loads normally.

## Capability profiles — the part that surprises people

`crates/harness-engine/src/capabilities.rs` filters which skills each app shows.
It reads the `HARNESS_APP_PROFILE` environment variable:

| Value | Profile |
| --- | --- |
| `altair` | `AppProfile::Altair` |
| `deneb` | `AppProfile::Deneb` |
| `vega` | `AppProfile::Vega` |
| unset / anything else | `AppProfile::Shared` |

```rust
pub fn skill_visible(name: &str) -> bool {
    match active() {
        AppProfile::Shared | AppProfile::Vega => true,
        AppProfile::Altair | AppProfile::Deneb => {
            API_SKILLS.contains(&name) || !KNOWN_SKILLS.contains(&name)
        }
    }
}
```

The rule is: **a known skill is hidden from the API apps unless allow-listed; an
unknown skill is always visible.** This is deliberate — the module doc says
*"Unknown, user-installed items remain visible so custom extensions are not
silently hidden."*

Practical consequence: **adding a new skill and listing it in `KNOWN_SKILLS`
hides it from Altair and Deneb.** That is why `theme-builder` is intentionally
absent from `KNOWN_SKILLS` — it is as useful in Altair and Deneb as in Vega.

Current state:

| Skill | Vega / Shared | Altair / Deneb |
| --- | --- | --- |
| `journal-check`, `planner-critic`, `subagent-review`, `cloudflare-fetch`, `long-document-formatter` | shown | shown (allow-listed) |
| `chunked-reasoning`, `automation-health`, `photocraft-design` | shown | **hidden** |
| `markdown-formatter`, `theme-builder`, and any custom skill | shown | shown (not in `KNOWN_SKILLS`) |

The same pattern covers plugins and Linux tools via `plugin_visible` and
`tool_visible`.

## How skills get installed

There are four routes to `~/.config/sirius-harness/skills/`.

**1. Bundled app assets.** A source directory in the repo:

```text
apps/vega-gtk/assets/skills/<name>/SKILL.md
```

Vega copies this tree at build time (`package-appimage.sh` line ~36) and
`packaging/setup-assets.sh` installs each skill into the config dir on first
run. Its loop skips existing directories:

```bash
for skill in "$ASSETS"/skills/*; do
  [ -e "$CONFIG/skills/$name" ] || cp -a "$skill" "$CONFIG/skills/$name"
done
```

So a user's edit to an installed skill is never overwritten.

**2. The signed update archive.** `plugins::auto_update()` fetches
`updates.json` from the `latest-updates` release, verifies a SHA-256 against a
pinned public key, and `install_skill_tree` copies
`apps/vega-gtk/assets/skills`, `content/skills`, and `apps/local-harness/skills`
from the archive. This is how an existing install picks up a new skill without
reinstalling the app.

**3. Plugins.** A plugin package lists skill paths; `install_skill_files`
copies each into `skills/<dir-name>/SKILL.md`, where the directory name comes
from the skill path's parent (`skills/photocraft-design/SKILL.md` →
`photocraft-design`). Plugin skill paths may not be absolute or contain `..`,
and must resolve inside the package.

**4. By hand.** Create the directory and drop a `SKILL.md` in it. No restart of
anything but the app is needed; skills are read on each run.

### Known gap

Altair GTK has **no `assets/` directory and no `setup-assets.sh`**. It ships no
skills of its own. Its AppImage contains no `SKILL.md` at all.

This does not stop Altair *using* skills — it reads the same shared config
directory, which Vega's installer or the update archive populates. But on a
machine where **only Altair** is installed, `load_skills` finds nothing and
falls back to a single hard-coded entry:

```rust
if skills.is_empty() { skills.push(("journal-check", "...")); }
```

Fixing it means giving Altair an `assets/skills` tree, a `setup-assets.sh` like
Vega's, a copy step in `package-appimage.sh`, and the equivalent in
`apps/altair-gtk/flatpak.yml`. Deliberately not done yet — it touches two
release paths.

## Disabling a skill

Settings → Skills writes the disabled names into app state, which becomes
`Config::disabled_skills`. They are filtered out of the prompt list in
`agent.rs` and refused by the tool at load time. Per-app and per-user; the file
itself is untouched.

For Vega the list persists in `~/.config/vega/gtk-settings.json`
(`disabled_skills`); the Electron apps use their own settings stores.

## Adding a skill — checklist

1. Create `apps/vega-gtk/assets/skills/<name>/SKILL.md`.
2. Frontmatter: `name:` exactly matching the directory, and a `description:`
   that states **when** to use it, since that is all the model sees.
3. Decide the profile question: leave it out of `KNOWN_SKILLS` unless it should
   be hidden from Altair and Deneb.
4. To use it immediately without a release, copy it to
   `~/.config/sirius-harness/skills/<name>/SKILL.md`.
5. Verify (below).
6. Bump the apps that carry it and push so CI rebuilds the bundles.

## Verification

A permanent probe ships with the engine. Use it instead of writing throwaway
examples:

```bash
# what the current profile sees, and whether each is actually loadable
cargo run -q -p harness-engine --example skills

# what a specific app's profile sees
HARNESS_APP_PROFILE=altair cargo run -q -p harness-engine --example skills
```

Source: `crates/harness-engine/examples/skills.rs`. It prints the active
profile, the skills root, the name + description the prompt will list, and then
re-reads each one from `<root>/<name>/SKILL.md` — so it catches the case where a
skill is advertised but not loadable.

Expected counts on a fully installed machine (10 skill directories):

| Profile | Visible |
| --- | --- |
| `vega`, unset | 10 |
| `altair`, `deneb` | 7 |

If Altair shows fewer than expected, something was added to `KNOWN_SKILLS`
without being added to `API_SKILLS`.

Check the frontmatter parses the way the loader will — quotes are not stripped,
and only the first 20 lines are read:

```bash
python3 - <<'EOF'
import pathlib
t = pathlib.Path.home().join(".config/sirius-harness/skills/theme-builder/SKILL.md").read_text()
name = desc = ""
for line in t.splitlines()[:20]:
    if line.startswith("name:"): name = line[5:].strip()
    elif line.startswith("description:"): desc = line[12:].strip()
    elif line.strip() == "---" and name: break
print("name:", repr(name)); print("description:", repr(desc[:60]))
EOF
```

`name` must be non-empty and free of quotes.

## Sharp edges

- **Quoted frontmatter.** `name: "foo"` yields the name `"foo"` with quotes.
- **Frontmatter past line 20 is ignored.** Long preambles silently drop fields.
- **Directory name must equal `name:`.** The tool looks up by directory; the
  prompt lists by frontmatter. A mismatch means the model is told about a skill
  it cannot load — `unknown skill`.
- **Adding to `KNOWN_SKILLS` hides it from Altair and Deneb.** The allow-list is
  `API_SKILLS`; anything known but not allow-listed disappears there. If the
  system prompt names a skill, make that line conditional on it being visible —
  `reasoning_hint()` in `agent.rs` is the worked example, and the `skill` tool
  does **not** enforce the profile, so an unconditional mention works by luck or
  fails with `unknown skill`.
- **`display-name` does nothing today.** The UI shows `name`.
- **The manifest is optional but all-or-nothing per skill.** If an entry exists
  and the file has changed, the load fails. Editing an installed plugin skill by
  hand will break it; copy it out first.
- **Skills are read per run**, not cached, so a new file appears on the next
  launch. Settings panels list them at open time.
