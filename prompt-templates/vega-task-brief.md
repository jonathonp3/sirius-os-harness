# Task: <short title>

## Goal

<One paragraph describing the user-visible outcome.>

## Source of truth

- `<path/to/README.md>`
- `<path/to/data.json>`
- `<existing code or design references>`

Read these before changing anything. If a path is missing, stop and report it.

## Discovery

Before implementation, write `discovery.md` with:

- files and directories inspected
- real data sources, schemas, and counts
- relevant apps, services, or APIs
- constraints and unknowns
- acceptance criteria

## Deliverable

- `<artifact to create or change>`
- `<where it lives>`
- `<how the user will open or run it>`

## Required behavior

- `<specific behavior>`
- `<edge cases>`
- `<loading, empty, and error states>`
- `<responsive behavior>`
- `<accessibility behavior>`

## Skills to use

- `<skill-name>` — `<why>`

## Plugins / tools

- `<worker-pool, MCP server, provider, etc.>` — `<why>`

## Constraints

- Do not touch `<unrelated paths>`.
- Do not add dependencies unless `<condition>`.
- Keep changes focused and reviewable.
- No secrets in source, logs, config, or the final answer.
- Respect workspace-write and approval boundaries.

## Acceptance tests

1. `<command or browser check>`
2. `<expected result>`
3. `<edge case>`

For web UI work, include:

- page and all data dependencies return HTTP 200
- rendered item count matches real data
- search/filter/toggle interactions verified
- browser console has no errors
- desktop 1440x1000 and mobile 390x844 screenshots

## Verification

- Run the acceptance tests.
- Record raw results.
- Use a separate read-only verifier for substantial work.
- Do not mark complete from a subagent summary.
- Report anything not verified.

## Out of scope

- `<non-goal>`
- `<non-goal>`

## Final report

- files changed
- tests run and results
- screenshot or evidence paths
- known limitations
- anything unverified

## Stop conditions

Stop and ask before:

- deleting or moving unrelated files
- changing system configuration
- installing packages or plugins
- using credentials
- running a destructive migration
