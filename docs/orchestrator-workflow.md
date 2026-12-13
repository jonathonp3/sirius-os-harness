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

`merge_child` does **not** run tests. The runner runs the configured test
command on the final integrated branch. A child that was already merged is
reported as already integrated; the runner skips it with
`RUNNER: skipping already integrated child`.

## Questions

A child that hits ambiguity calls:

```json
{"question":"Which playlist export format should v1 use?","details":"M3U8 is proposed; CSV would add a second exporter."}
```

This stops the child immediately. The engine writes
`.agent-questions/<timestamp>-child.json` in the child workspace and reports
`NEEDS_INPUT` to the orchestrator. The orchestrator can then call `ask_user`
with the aggregated question.

`ask_user` stops the **whole run** and writes
`.agent-questions/<timestamp>-orchestrator.json` in the runner workspace. The
runner detects question files, prints:

```text
RUNNER: NEEDS INPUT
  .../questions/...json: {"question":"...","details":"..."}
  answer the question, then rerun or resume; workspace kept: ...
```

and exits non-zero without validating, merging or pushing. There is no
automatic answer path: a human must answer, then rerun (or resume the session
with the answer in the prompt). The workspace and branches are kept.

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
- A question stops the run; answering is a new prompt/resume, not an inline
  chat UI.
- The orchestrator cannot run tests itself. It relies on child evidence and the
  runner's final gate.
- Merge order still matters; the orchestrator should merge the most
  foundational child first.
