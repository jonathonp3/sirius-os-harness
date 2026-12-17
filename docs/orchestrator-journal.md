# Orchestrator journal and recovery

Orchestrator context is the expensive, fragile part of a multi-model run: it
accumulates plans, spawn calls and child reports until a context reset or
pruning event loses the thread. The journal moves that state onto disk so a
resumed session can continue instead of redoing work.

## Where it lives

```text
~/.config/sirius-harness/agent-runs/sessions/<session-id>/
  journal.jsonl     append-only events
  reports/<task>.md full child reports
```

Set `HARNESS_AGENT_RUNS` to relocate the agent-runs root.

## Events

```json
{"kind":"plan","plan_id":"plan-…","objective":"…"}
{"kind":"spawn","task_id":"task-…","plan_id":"plan-…","task":"…","machine":"pc2-9b"}
{"kind":"result","task_id":"task-…","state":"complete","summary":"…",
 "report":"…/reports/task-….md","branch":"agent/child-…","workspace":"…"}
```

The journal is append-only JSONL, so a crash mid-write loses at most the last
line. `plan`, `spawn` and `result` are written by the engine; no tool call is
needed.

## What the model sees on resume

At the start of each orchestrator run the engine builds a compact block from the
session journal and appends it to the system prompt:

```text
=== ORCHESTRATOR JOURNAL (durable, recovered after a context reset) ===
PLANS:
PLAN plan-1: rewrite the parser
TASKS AND RESULTS (oldest to newest):
TASK task-1 [running] plan=plan-1: add a parser test
RESULT task-1 [complete] branch=agent/child-1 report=…/reports/task-1.md: parser test added
Continue from this state; do not redo completed tasks. The full reports are on disk.
=== END ORCHESTRATOR JOURNAL ===
```

The block is capped at 4000 characters; if it grows, the oldest entries are
dropped first. Child reports are capped at **2000 characters** in the parent's
context; the full text stays in `reports/<task>.md`.

## Recovery procedure

```bash
# Find the session and read the journal without a model
ls ~/.config/sirius-harness/agent-runs/sessions/
cat ~/.config/sirius-harness/agent-runs/sessions/<id>/journal.jsonl

# Continue the same session
harness-desktop --workspace <workspace> run "Continue from the orchestrator journal" \
  --resume <id>
```

The resumed run receives the journal block automatically, so it knows which
plans were active, which tasks ran, which branches and workspaces exist, and
where the full reports are. It should not repeat completed tasks.

## Why 2k reports

An orchestrator on a 32768/3 host has ~11k tokens per slot. A 2k child report
plus the plan and the new instruction leaves room for several children; an 8k
report from one child can consume the remainder of the window and cause the
exact compaction the journal is meant to survive.

## Related

- [Tunables and budgets](tunables.md)
- [Running an agent in an isolated repository](repo-runner.md)
