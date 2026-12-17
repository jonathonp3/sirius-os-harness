---
name: planner-critic
display-name: Planner Critic
description: Use for complex or high-stakes work. Produce a schema-validated plan, execute it in verified chunks, then validate an independent PASS/FAIL critique.
---

# Planner Critic

Use for complex work, risky changes, or tasks where a wrong answer is expensive.

Do not use for simple lookups or one-line edits.

## 1. Plan

Produce a JSON plan with exactly these keys:

```json
{
  "goal": "one sentence",
  "steps": ["1-7 short steps"],
  "assumptions": ["..."],
  "tools_needed": ["calculate", "bash"],
  "risks": ["..."]
}
```

Call the `validate_plan` tool with that object. If it returns invalid, fix the
JSON and retry once.

## 2. Execute

Work one step at a time.

- Use `calculate` for arithmetic.
- Use `date_math` for date arithmetic.
- Use tests or commands for code.
- Record the result of each step before continuing.

If a step fails, stop and revise the plan. Do not continue on an unverified
assumption.

## 3. Critique

After the steps, produce:

```json
{
  "status": "PASS",
  "issues": []
}
```

or:

```json
{
  "status": "FAIL",
  "issues": ["concrete problem"]
}
```

Allowed statuses:

```text
PASS
FAIL
NEED_TOOL
ASK_USER
```

Call `validate_critique` with it. `FAIL` requires at least one issue.

## 4. Final

For a reasoning question:

```text
ANSWER: <value>
```

For code:

```text
Tests:
- <command> → <pass/fail/result>
```

## Rules

- The planner does not execute anything.
- The critic does not rewrite the answer; it only reports problems.
- The parent decides.
- Keep the plan under 7 steps.
- Do not invent tool results.
