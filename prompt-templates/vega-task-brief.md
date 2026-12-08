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

## Execution plan

Work in thin vertical slices. For each phase: inspect, change, test, and write a
short result to disk.

1. `<smallest useful slice>`
2. `<next slice>`
3. `<hardening and edge cases>`
4. `<verification and cleanup>`

Do not start the next phase on an unverified one.

## Context and KV-cache budget

- Target active context at or below 50% of the 32k window (~16k tokens).
- Keep this prompt under 1,200 words.
- Read targeted file ranges, not entire directories or logs.
- Do not re-read unchanged files.
- Persist decisions and evidence to `discovery.md` / `verification.md`.
- Cap command output and write large output to files.
- Keep the instruction prefix stable so prompt caching can be reused.
- Ask for bounded output and checkpoint before the step limit.
- Use subagents only for independent work; keep concurrent model jobs minimal.
- Start a fresh session for a later phase if the history becomes long.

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

## Failure handling

- Start with the smallest end-to-end slice that can be tested.
- Checkpoint after each phase with `git status` and a focused diff.
- Fix the smallest failing change; do not rewrite working code.
- Stop and ask if the source of truth is missing or ambiguous.
- After two failed attempts, report the blocker and evidence.
- Keep changes reversible; back up configuration before switching it.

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
