# Skills

Skills are Markdown procedures loaded lazily by the local agent.

## Locations

```text
~/.config/sirius-harness/skills/<name>/SKILL.md
```

Plugin packages may also ship skills. Installing the plugin copies them into the same directory.

## Format

```markdown
---
name: example
display-name: Example
description: Use this procedure when the task matches this description.
---

# Example

1. Read the input.
2. Apply the procedure.
3. Verify the result.
```

The frontmatter `description` is what the model sees when choosing a skill.

## Usage

In chat:

```text
@example
```

or:

```text
Use the skill tool to load example.
```

The agent can also load a skill by name when the task matches its description.

## Installed skills

Current repository skills:

- `planner-critic`
- `chunked-reasoning`
- `subagent-review`
- `automation-health`
- `cloudflare-fetch`
- `long-document-formatter`
- `markdown-formatter` (inside its plugin)
- `photocraft-design` (inside the PhotoCraft bundle)
- `journal-check` (inside `linux-ops`)
- `theme-builder` — builds and installs an app-level colour theme for Altair, Vega, Deneb, or Lyra (GtkSourceView XML or the apps' Electron CSS); not for system GTK4/libadwaita themes
- `github-safe-work` — isolates code changes in a worktree and `agent/*` branch, keeps commits tested, and never pushes to `main` or merges without approval; applies to chat, orchestrator and remote-model runs alike

## Long documents

Use `long-document-formatter` with:

```text
read_file offset/limit
append_file
```

The agent reads a chunk, formats it, appends it, and verifies the assembled file.

## Cloudflare

Use `cloudflare-fetch` when a public page returns:

```text
403 Forbidden
Just a moment...
```

It tries a rendered-text reader and public alternates. It does not bypass CAPTCHAs, authentication, or paywalls.

## PhotoCraft

Use `photocraft-design` for the role-separated design workflow:

```text
document_inspect
document_check
document_export
vision_critique
```

The deterministic validator is authoritative; the vision critic only observes.

## Safe repository work

`github-safe-work` is the procedure to load before touching a git repository or
GitHub project. It does not depend on the model or mode:

- every task gets a `git worktree` and an `agent/<slug>` branch based on
  `origin/<default>`; the user's checkout is never edited, cleaned or reset;
- commits are small and tested, and the branch is the only thing pushed — never
  `main`, never a force-push, never a merge or tag;
- in orchestrator mode the coordinator creates one worktree per writing child,
  forbids shared files, reviews each diff and integrates on one branch;
- pushing, opening a draft PR and merging are separate approval gates.

The full stop conditions and handoff format live in
`apps/vega/assets/skills/github-safe-work/SKILL.md`.

For non-interactive runs, `sirius-runner` wraps the whole run: it refuses a
dirty checkout, creates the isolated workspace, starts the agent with a
bwrap-confined shell, and validates the branch, commits, artifacts and tests afterwards (see
[repo-runner.md](repo-runner.md)). The skill remains the procedure for agents
that run inside an app.

The `repo-guard` plugin enforces the mechanical parts: `plugin__repo_preflight`,
`plugin__worktree_create`, `plugin__worktree_status` and
`plugin__worktree_finish` create and inspect worktrees directly, refusing
unfinished merges, non-`agent/*` branches and dirty removals. They never push,
merge or delete branches. Use them instead of raw `git worktree` when present.

## Related

- [Plugins](plugins.md)
- [PhotoCraft](photocraft.md)
- [Markdown formatter](../plugins/markdown-formatter/skills/markdown-formatter/SKILL.md)
