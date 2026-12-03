---
name: subagent-review
display-name: Subagent Review
description: Use for high-risk decisions, complex debugging, or multi-file changes. Spawn at most one independent reviewer before committing to the approach.
---

# Subagent Review

Use this for risky or non-obvious work, not routine tasks.

## Tool

Call the `subagent` tool directly. Never run `subagent` as a shell command.

```json
{"task": "self-contained review brief"}
```

The shell command `subagent` does not exist; trying it from `bash` will fail.

## When

- architecture or security decision
- destructive or hard-to-reverse change
- repeated failed attempts
- multiple plausible root causes
- large change spanning several files

Do not use it for simple lookups or one-line edits.

## Procedure

1. State the decision, the evidence, and the remaining uncertainty.
2. Spawn exactly one subagent with a self-contained brief.
   Keep the review under 250 words and at most 3 tool calls; return findings only.
3. Ask it to find contradictions, missing checks, and safer alternatives.
4. Tell it not to use tools; the evidence is supplied in the brief.
5. Tell it not to edit files or run destructive commands.
6. Verify every claim it returns against the workspace or live system.
7. Parent decides; do not merge the review blindly.

## Review brief

```text
Review this decision independently.

Decision:
<what we plan to do>

Evidence:
<facts, commands, files>

Question:
What is wrong, missing, or risky?
Return only concrete problems and checks I should run.
Keep the response under 250 words.
Do not edit files or run destructive commands.
```

## Result

Report:

```text
Review outcome: agreed | changed | unresolved
Concrete findings:
- ...
Checks performed:
- ...
```
