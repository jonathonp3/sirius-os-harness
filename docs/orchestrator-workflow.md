# Orchestrator integration and questions

The orchestrator is the integration manager. Children write their own branches;
the orchestrator decides what to merge; the runner validates and the human
merges to `main`.

## Authority

| Actor | Write | Merge | Push | Main |
| --- | --- | --- | --- | --- |
| Subagent | Its own branch only | No | No | No |
| Orchestrator | No file edits | Child branches → task branch via `merge_child` | No | No |
| Runner | No edits | Validates/skips integrated branches | `--push --pr` only | No |
| Human | Anything | Yes | Yes | Yes |

The orchestrator has no shell. `merge_child` is the only way it integrates, so
it cannot switch branches, force a merge or edit conflict markers.

## `merge_child`

The orchestrator calls:

```json
{"child":"agent/child-1a26e...-1"}
```

`child` may be the branch name from the subagent result or the child workspace
id. The engine:

1. finds that branch in `<workspace>/.agent-children/`;
2. refuses `main`/`master` and any parent branch not named `agent/*`;
3. refuses a child whose `.agent-result.json` is not `complete`;
4. fetches the branch and merges it into the current agent branch with
   `--no-ff`;
5. returns a compact result, for example
   `merged agent/child-...: 1 file changed, 2 insertions(+)`;
6. aborts on conflict, lists the files and tells the orchestrator to ask the
   user. It never resolves conflicts itself.

`merge_child` runs the configured test command after a successful merge by
default (the runner's `--test`, passed to the engine as
`HARNESS_TEST_COMMAND`). Pass `"run_tests": false` to skip it. A failed test
leaves the merge in place, records `state: "tests_failed"` in the journal, and
returns the failure to the orchestrator; the runner's final test gate still
fails the run. A child that was already merged is reported as already
integrated; the runner skips it with
`RUNNER: skipping already integrated child`.

The orchestrator can also call `run_tests` at any point. It runs the same
command and returns pass/fail plus a 2k output tail.

## Questions

A child that hits ambiguity calls:

```json
{"question":"Which playlist export format should v1 use?","details":"M3U8 is proposed; CSV would add a second exporter."}
```

This stops the child immediately. The engine writes
`.agent-questions/<timestamp>-child.json` in the child workspace and reports
`NEEDS_INPUT` to the orchestrator. The orchestrator can then call `ask_user`
with the aggregated question.

`ask_user` pauses the run and asks in the CLI:

```text
[question] Which export format should the playlist use?
[details] M3U8 is proposed; CSV would add a second exporter.
answer> _
```

The answer is returned to the orchestrator as a tool result and the **same run
continues**. If stdin is not a terminal (CI, background job, or a client that
does not support questions), `ask_user` falls back to writing
`.agent-questions/<timestamp>-orchestrator.json` in the runner workspace and
stopping. The runner detects question files, prints:

```text
RUNNER: NEEDS INPUT
  .../questions/...json: {"question":"...","details":"..."}
  answer the question, then rerun or resume; workspace kept: ...
```

and exits non-zero without validating, merging or pushing. The unanswered
fallback still requires a human to answer, then rerun or resume. The workspace
and branches are kept. GUI clients that do not implement `EventSink::question`
use this fallback; the CLI uses the interactive prompt.

## Child restrictions

Children still have `bash` for tests and `git add/commit`, but the sandbox
rejects:

```text
git push, merge, rebase, fetch, pull, remote, update-ref, tag,
cherry-pick, reset, clean
```

The check ignores commit messages that merely mention those words. This is a
behavioural guard, not a security boundary against a hostile shell; the child
workspace is still a disposable clone.

## Recommended flow

```text
spec / open questions
  -> orchestrator asks user if needed
  -> spawn one child per branch
  -> child commits, reports branch
  -> orchestrator reviews, calls merge_child in order
  -> conflict or failed child -> ask_user, stop
  -> runner validates final branch, runs tests
  -> --push --pr opens a draft PR
  -> human reviews and merges to main
```

## Limitations

- Conflict resolution is deliberately human.
- Interactive answers are implemented for the CLI; GUI clients still fall back
  to a question file until their sinks implement `EventSink::question`.
- A failed post-merge test does not roll back the merge; it stops the
  integration flow and the runner still fails validation. The branches are kept
  for inspection.
- Merge order still matters; the orchestrator should merge the most
  foundational child first.
