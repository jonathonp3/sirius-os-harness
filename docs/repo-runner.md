# Running an agent in an isolated repository

`sirius-runner` wraps one agent run around one isolated git workspace and
validates the result. It is the mechanical counterpart to the `github-safe-work` skill: the
agent cannot reach the user's checkout, and a run that produces no branch, a
default-branch commit, build artifacts, or failing tests is reported as failed
instead of "done".

## What it guarantees

| Concern | Guarantee |
| --- | --- |
| User's checkout | Refused when dirty unless `--allow-dirty`; never edited, cleaned, reset or stashed |
| Isolation | A local shared clone at `~/agent-worktrees/<repo>/<slug>-<ts>` on `agent/<slug>-<ts>` from `origin/<default>` |
| Shell escape | The agent runs with `HARNESS_BASH_SANDBOX=1`: bash is wrapped in `bwrap` with the workspace writable and the rest of `$HOME` read-only; `host_bash`, plugin and MCP tools are hidden |
| Commit hygiene | Must commit on the agent branch; committed `target/`, `node_modules/`, `.venv`, `__pycache__` etc. fail validation |
| Tests | Optional `--test` command runs in the worktree and must exit 0 |
| Child workspaces | Each writing subagent gets its own shared clone under `<workspace>/.agent-children/<session>` on `agent/child-<session>`; the coordinator is read-only |
| Integration | The orchestrator can merge child branches with `merge_child`; the runner merges anything still unmerged, skips already-integrated branches, aborts on conflict and keeps both branches |
| Remote | By default nothing is pushed. `--push` publishes the validated agent branch; `--pr` also opens a draft PR. It never pushes main, force-pushes, merges, tags or deletes branches |

## Usage

```bash
cargo build --release -p harness-runner

target/release/sirius-runner \
  --repo /path/to/checkout \
  --task fix-parser \
  --test "cargo test" \
  -- harness-desktop --workspace . --yes --temperature 0 run "Add the feature and tests"
```

Every argument after `--` is the agent command; the runner sets the working
directory and `HARNESS_WORKSPACE` to the workspace, so the agent command should
not pass a workspace of its own (`--workspace .` is enough).

Example with the repo's local provider registry:

```bash
target/release/sirius-runner --repo ~/src/project --task add-stats \
  --test "cargo test" -- \
  target/release/harness-desktop --registry ~/Documents/orch-registry.json \
    --profile local-qwen4 --yes --temperature 0 \
    run "Implement the task, add tests, commit on the branch"
```

## Validation report

```text
RUNNER: repo     /home/user/src/project
RUNNER: base     origin/main
RUNNER: branch   agent/add-stats-1797130979
RUNNER: workspace /home/user/agent-worktrees/project/add-stats-1797130979
...
RUNNER: commits  1 ahead of origin/main
RUNNER: diffstat
 src/lib.rs | 12 +++++++++
RUNNER: OK
  branch   agent/add-stats-1797130979
  next     git -C /home/user/src/project merge --ff-only agent/add-stats-1797130979
  cleanup  git -C /home/user/src/project worktree remove ...
```

A failed run prints `RUNNER: FAILED` with the reason and keeps the workspace
and child workspaces for inspection. The runner never deletes them
automatically.

The engine writes a `.agent-result.json` marker into every child workspace.
The runner skips children marked `failed`, and when a retry reuses a branch
name it integrates only the newest complete attempt and reports
`skipping superseded child`. Superseded and failed workspaces are left on disk
when the run fails; they are removed only after a successful validation.

When orchestrator children run, the report also lists the integrated child
branches. Integration is sequential and deterministic; a merge conflict aborts
the merge, reports the conflicting files, leaves the child branches and
workspaces intact, and exits non-zero.

## Sandbox details

The agent's `bash` tool becomes:

```text
bwrap --ro-bind /usr /usr --ro-bind /etc /etc --dev /dev --proc /proc
      --tmpfs /tmp --ro-bind $HOME $HOME --bind <workspace> <workspace>
      --chdir <workspace> --unshare-pid --die-with-parent bash -lc <command>
```

The workspace bind comes last, so it wins over the read-only home. `~/.cargo` is
rebound writable so builds can use and update the cargo cache. `host_bash`,
`plugin__*` and `mcp__*` tools are removed from the tool list in this mode;
`HARNESS_BASH_SANDBOX=0` disables the sandbox for a deliberate host run.

## Enforcement

- When the agent command contains `--mode orchestrator`, the runner **requires**
  at least one child workspace. An orchestration that never delegates fails
  validation; the coordinator cannot quietly do everything in the parent.
- The coordinator is read-only inside the engine; groundwork must be committed
  before the run or delegated as a child task. That is deliberate: a coordinator
  that can edit is a coordinator that can bypass the child isolation.
- Conflict resolution stays human. The runner never picks a side.

## Distribution

The packaged apps bundle `sirius-runner` in their helpers; `setup-assets.sh`
installs it to `~/.local/bin/sirius-runner` next to the other helpers. From a
source checkout, `cargo build --release -p harness-runner` produces the same
binary.

## Wrong-repo preflight

Pass one or more required files and a README marker before the agent starts:

```bash
sirius-runner --repo "$HOME/sirius-os-audio"   --require-file docs/SPEC.md   --require-file docs/PROTOCOL.md   --require-text "Sirius OS Audio"   ...
```

A missing file or a README that does not contain the marker aborts before the
clone or the agent. This catches a mistyped `--repo` or an app session still
pointing at another project. Do not disable it to "make the run start"; fix the
path instead.

## Limits

- The workspace is a local shared clone, not a linked git worktree: a linked
  worktree keeps its admin files in the original `.git`, which the sandbox makes
  read-only, so the agent could not commit. The clone keeps every git write
  inside the writable workspace; merge back with the printed `fetch` command.
- Child workspaces are clones of the runner workspace at spawn time, so they
  see its committed state only. The coordinator cannot edit that state; any
  groundwork must be committed before the run, or delegated as a child task.
- A child that produces no commit fails integration; an empty branch is not
  silently merged.
- `ask_user` pauses for an answer in an interactive CLI and continues the same
  run. When stdin is not a terminal, it writes `.agent-questions/*.json` and
  stops; the runner prints `NEEDS INPUT` and keeps the workspace. Child
  `needs_input` always stops the child and is surfaced by the runner.
- `merge_child` runs the configured `--test` command after each successful
  merge unless `run_tests: false` is passed. A failing test records
  `tests_failed` and is also caught by the runner's final gate.
- If `HARNESS_CHILD_WORKSPACES` is unset (a sandboxed run without the runner),
  the engine keeps the safe fallback: one child at a time.
- The runner validates a branch; it does not review code. A human or the
  coordinator still reads the diff.
- It starts from `origin/<default>`, so uncommitted work is excluded even with
  `--allow-dirty`; the checkout itself is left exactly as it was.

## Related

- [GitHub safe work skill](skills.md#safe-repository-work)
- [GitHub workflow: validated branch to draft PR](github-workflow.md)
- [Orchestrator journal and recovery](orchestrator-journal.md)
- [llama.cpp upgrade procedure](llama-upgrade.md)
