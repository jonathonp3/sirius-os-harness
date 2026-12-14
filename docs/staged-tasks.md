# Staged tasks

Staged mode keeps one step in the model context at a time. The harness holds the
whole task, so future steps are never read until they are due.

Add this block to a normal prompt:

```text
<task-steps>
{
  "objective": "Implement the audio library",
  "steps": [
    {
      "id": "1",
      "task": "Engine library module",
      "acceptance": ["roots", "scan", "metadata", "search", "tests"],
      "test": "cargo test -p sirius-audio-engine"
    },
    {
      "id": "2",
      "task": "Protocol mapping",
      "acceptance": ["Track", "Album", "Artist", "scan status"]
    }
  ]
}
</task-steps>

Continue with the existing user instructions outside the block.
```

The model receives:

```text
system prompt
completed-step ledger
current step only
```

When the step is genuinely complete, the model calls:

```json
{
  "summary": "Added library.rs and tests",
  "files": ["crates/engine/src/library.rs"],
  "tests": "cargo test --workspace: passed"
}
```

Before accepting the checkpoint, the harness runs the step's optional `test`
command in the workspace. A non-zero exit rejects `complete_step` and keeps the
step active; the model receives the test output tail.

The harness then:

1. records a `step_complete` session event,
2. appends the summary to a bounded ledger,
3. discards the step's tool/chat context,
4. starts the next step in a fresh context.

The full transcript remains in the session log for the UI; it is not sent back
to the model.

If the model stops without calling `complete_step`, the harness keeps the step
active instead of advancing. There is no UI yet; this is engine-level mode.
