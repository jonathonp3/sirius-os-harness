# Example — website from a README

## Rough request

```text
Create a website build based on the README in ~/my-project.
```

## What the webchat should return

```text
# Task: Build a project website from the README

## Goal

Create a responsive project website for `~/my-project` that presents the
project clearly and accurately, using the README as the primary source of truth.

## Source of truth

- `~/my-project/README.md`
- `~/my-project/` existing docs, assets, examples, and package metadata
- `~/my-project/LICENSE` if present

Read the README and inspect the project before writing any page. If the README
is missing or incomplete, stop and list what is missing; do not invent features,
claims, screenshots, or benchmarks.

## Discovery

Before implementation, write `discovery.md` containing:

- project name, purpose, and intended audience
- real features, commands, and limitations from the README
- existing logos, screenshots, fonts, and brand assets
- repository links, package names, and supported platforms
- what is undocumented or uncertain
- acceptance criteria for the page

## Execution plan

Work in thin slices:

1. One-page static shell with real README-derived copy
2. Responsive layout and navigation
3. Accessibility and visual polish
4. Functional and visual verification

Do not start the next slice until the current one passes its checks.

## Deliverable

- A static site under `~/my-project/site/`
- Entry point: `~/my-project/site/index.html`
- Local assets only; no build step required
- The page must open correctly through:

  ```bash
  cd ~/my-project/site
  python3 -m http.server 8799 --bind 127.0.0.1
  ```

## Required behavior

- Clear hero with project name, one-sentence value statement, primary CTA, and
  repository link
- Sections for features, quick start, screenshots/examples, and limitations
- Copy that matches the README; no invented capabilities
- Responsive layout at 1440 px and 390 px
- Accessible headings, labels, focus states, and sufficient contrast
- Loading/empty/error handling only if the page fetches data
- No external JavaScript, CSS, fonts, or analytics
- No fake screenshots; use real project assets or a clearly labeled placeholder

## Context and KV-cache budget

- Keep the prompt under 1,200 words.
- Read only relevant README sections and existing assets.
- Do not paste the full README into the chat; reference its path.
- Do not re-read unchanged files between phases.
- Write findings to `discovery.md` and evidence to `verification.md`.
- Cap command output; do not dump full build logs.
- Use one implementation thread; no duplicate subagents or parallel heavy jobs.
- Start a fresh session for a later phase if the conversation becomes long.

## Skills to use

- `verified-web-ui` — full discovery, implementation, functional gate, and
  visual gate
- `visual-review` — desktop/mobile design critique
- `responsive-audit` — 390/768/1440 px layout checks
- `accessibility-review` — headings, keyboard focus, contrast, labels

## Plugins / tools

None. This is a static page; do not use worker-pool or remote providers.

## Constraints

- Do not modify the README or unrelated project files.
- Do not add a framework or package dependencies.
- Do not copy secrets, private URLs, or internal notes into the site.
- Keep the site self-contained under `~/my-project/site/`.
- Respect workspace-write and approval boundaries.

## Failure handling

- Build the simplest complete page before adding polish.
- Check the page and every asset after each slice.
- Fix the smallest failing change; do not rewrite working sections.
- Stop and ask if the README is missing or a product claim is undocumented.
- After two failed attempts, report the blocker and evidence.
- Keep the site reversible so a failed redesign can be reverted.

## Acceptance tests

1. `index.html` and every local asset return HTTP 200.
2. The page renders the project name, value statement, at least three real
   features, quick-start commands, and a limitations section.
3. Every feature claim is traceable to the README or inspected project files.
4. Search/links work; no dead internal anchors.
5. Browser console has no errors or failed asset requests.
6. Desktop 1440x1000 and mobile 390x844 screenshots are captured.
7. Mobile has no horizontal scrolling or clipped CTAs.

## Verification

- Run the functional checks over HTTP.
- Review both screenshots against the visual rubric.
- Use a separate read-only verifier for the content and layout.
- Record raw results in `verification.md`.
- Do not mark complete from a subagent summary.
- Report any claim or visual state that remains unverified.

## Out of scope

- Deploying to a public host
- Buying a domain
- Writing new product features
- Creating fake benchmark results
- Redesigning the project's actual application

## Final report

- files created or changed
- source references used for each major claim
- commands and test results
- screenshot paths
- known limitations
- anything not verified

## Stop conditions

Stop and ask before:

- modifying files outside `~/my-project/site/`
- deleting or rewriting the README
- adding dependencies
- publishing or deploying anything
- using credentials or private services
```

## Assumptions

- `~/my-project` exists and has a README.
- The site should be static and self-contained.
- No deployment is requested.

## Open question

None.
