---
name: chunked-reasoning
display-name: Chunked Reasoning
description: Use for complex local-model work, long debugging, or multi-step decisions. Break the task into small verified chunks instead of one long reasoning chain.
---

# Chunked Reasoning

Use small reasoning chunks when a task is complex, uncertain, or likely to
exceed what a local 9B can hold reliably in one pass.

Do not use this for simple lookups or one-step edits.

## Plan

First produce a short plan:

```text
1. <one question or action>
   Check: <how we know it succeeded>

2. <one question or action>
   Check: <how we know it succeeded>
```

Limit the plan to 5–7 chunks.

## Execute one chunk

For each chunk:

1. State the single question being answered.
2. Gather only the evidence needed for that question.
3. Record the result.
4. Run a concrete self-test.
5. Carry forward verified facts only.

## Self-test gate

Every chunk must have a test that can fail. A claim without a test is not
complete.

Examples:

```text
code:       run the unit test, compile, or reproducer
command:    run the exact command and inspect its exit/status
arithmetic: recompute independently with a second method
file:       read back the bytes, size, or checksum
decision:   list the evidence for and against, then choose
```

If there is no test:

- write one
- or mark the chunk unverified and stop

Never pass a failed test forward because the explanation sounds plausible.

Do not mix several independent decisions in one chunk.

## Checkpoint

After each chunk, write:

```text
Verified:
- ...

Still unknown:
- ...

Next:
- ...
```

If a check fails:

- stop
- state what failed
- revise the plan
- do not continue on an unverified assumption

## Final synthesis

Build the final answer from verified chunk results only.

For reasoning tasks, end with exactly one line:

```text
ANSWER: <final value>
```

No text after that line.

For coding tasks, report:

```text
Tests:
- <command> → <pass/fail/result>
```

## Mode selection

Use this skill for:

- arithmetic and probability
- logic and quantifiers
- architecture or security decisions
- repeated failed attempts
- any high-stakes conclusion

Do not use it for simple lookups or routine edits; answer those directly.

## Delegation

For a risky decision, use the `subagent-review` skill once after the plan or
after a failed chunk. The reviewer gets a self-contained brief and must not edit
files.

## Anti-patterns

- one long chain of guesses
- carrying raw logs between chunks
- continuing after a failed check
- asking the model to “think harder” instead of narrowing the question
- spawning many subagents instead of one focused review
