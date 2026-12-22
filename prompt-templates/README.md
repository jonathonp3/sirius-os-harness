# Vega task prompt templates

Use these when you want ChatGPT or DeepSeek Chat to turn a rough idea into a
well-formed prompt for Vega / DeepSeek Harness.

Vega's composer **Templates** menu and the Prompt & workflow library in Vega
and Lyra embed these three prompt files for quick insertion.

## Files

| File | Purpose |
| --- | --- |
| `vega-task-formatter.md` | Paste this into ChatGPT/DeepSeek Chat. It interviews you briefly and outputs the final Vega prompt. |
| `vega-task-brief.md` | Blank structure the formatter follows. Useful when writing a prompt by hand. |
| `example-website-from-readme.md` | A filled example: “Build a website from `~/my-project/README.md`.” |

## Workflow

1. Open a webchat session.
2. Paste `vega-task-formatter.md`.
3. Add your rough request, for example:

   ```text
   Create a website build based on the README in ~/my-project.
   ```

4. Answer at most a few clarifying questions.
5. Copy the final fenced prompt into Vega.

## Rules of thumb

- Keep the final Vega prompt under about **1,500 words**.
- Give **paths**, not whole file contents.
- State **acceptance tests**, not just “make it good”.
- Name the relevant **skills** and **plugins**.
- Say what is **out of scope**.
- Never include API keys, tokens, passwords, or private keys.
- If the task is a web UI, require desktop and mobile screenshots.
- If the task is code, require tests and a final diff summary.
- If a worker or PC may be offline, do not make it a hard dependency unless the
  task explicitly needs it.

## Primary objectives

The formatter is designed around two goals:

1. **Do not fail the project**
   - discover the real environment before coding
   - start with a thin, testable slice
   - define acceptance tests and independent verification
   - stop on ambiguity instead of inventing data
   - keep changes reversible and report blockers early

2. **Do not waste context or KV cache**
   - path references instead of file dumps
   - targeted reads and bounded command output
   - write evidence to files, not into the chat history
   - avoid re-reading unchanged files or rerunning successful tests
   - keep the instruction prefix stable so prompt caching is reused
   - request bounded output and checkpoint before the step limit
   - use subagents only for independent work
   - keep the active context well below the 32k window
   - start a fresh session between large phases when history grows

The final prompt should be short enough to leave room for discovery, tool output,
and verification. A smaller context also keeps KV-cache memory and token latency
under control on the local GPU.
