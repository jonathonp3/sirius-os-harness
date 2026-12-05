# Verification and Routing

This policy separates **draft throughput** from **trust**.

PC2 and any additional executor machines are confidence-neutral. They increase
the rate at which draft work is produced, not the set of tasks that can be
accepted without verification. The verification gate is the real capacity
limit.

## Core rule

```text
More compute changes draft throughput.
It does not change what is safe to accept without verification.
```

The Host 9B is a better assessor, not a trusted one. It belongs in the
assessment path behind the same gate, not instead of it.

## Routing matrix

| Work | Draft engine | Verification gate | Acceptance |
| --- | --- | --- | --- |
| Formatting, transformation, first-pass draft | PC2/PC3 | Deterministic diff or test | Automatic if the gate passes |
| Independent parallel subtasks | PC2/PC3 | Per-subtask test or comparison | Automatic if every subtask passes |
| Code review, bug assessment | Host 9B | Executable tests and exact source citations | Gate; human review for high blast radius |
| Summaries and reports | Host 9B | Source citations and fact checklist | Gate |
| Administrative changes | Host 9B + human | Command transcript, exit codes, before/after state | Explicit human approval |
| Irreversible operations | Human | Rollback path and explicit approval | Human only |

Route by **verifiability** and **blast radius**, not by model size alone.

## Verification gates

### Code review

- Quote the exact source lines being discussed.
- Provide a failing test for every claimed bug.
- Provide a passing test for the corrected code.
- Run the tests and include the result.
- Reject a claim that cannot be demonstrated.

A fluent explanation is not evidence. For example, a model can invent a call
such as `sorted_list[len(sorted_list)]`, claim an odd-length list raises an
exception when it actually returns a wrong average, and then mark a wrong
median as correct. The fix may be correct while the diagnosis is wrong.

### Administrative work

- Capture the command and its exit code.
- Capture service and log state before and after.
- State the rollback command.
- Require explicit approval for destructive or irreversible actions.

### Summaries

- Cite files and line numbers.
- Mark missing or ambiguous facts as unknown.
- Do not add conclusions that are not in the source.
- Use a fact checklist for high-impact summaries.

## Result states

Every result shown to a user must be one of:

```text
Draft
Verified
Unverified
Disputed
```

Never present an unverified executor result as a final answer. Confidence in the
prose is not evidence.

## Model roles

```text
PC2 / PC3 4B:
  draft, bulk transformation, parallel independent work, first-pass generation

Host 9B:
  assessment, code review, summaries, final synthesis, conflict resolution

Human:
  irreversible operations, high-blast-radius decisions, gate exceptions
```

## Scaling

If compute is scaled without scaling the gate, the system produces wrong
answers faster and with more confidence. Additional machines can also increase
the verification queue when the gate is human review.

Before adding a fourth or fifth machine, measure:

- draft throughput
- gate throughput
- queue depth
- retry rate per task class
- escaped-error rate after the gate

## Related docs

- [Models and providers](models.md)
- [Worker pool](worker-pool.md)
- [Installation](install.md)
- [Features](features.md)
