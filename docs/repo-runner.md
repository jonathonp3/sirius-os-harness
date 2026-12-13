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
| Remote | The runner never pushes, merges, tags or deletes branches |

## Usage

```bash
cargo build --release -p harness-runner

target/release/sirius-runner \
  --repo /path/to/checkout \
  --task fix-parser \
  --test "cargo test" \
  -- altair --workspace . --yes --temperature 0 run "Add the feature and tests"
```

Every argument after `--` is the agent command; the runner sets the working
directory and `HARNESS_WORKSPACE` to the workspace, so the agent command should
not pass a workspace of its own (`--workspace .` is enough).

Example with the repo's local provider registry:

```bash
target/release/sirius-runner --repo ~/src/project --task add-stats \
  --test "cargo test" -- \
  target/release/altair --registry ~/Documents/orch-registry.json \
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
for inspection. The runner never deletes it automatically.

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

## Limits

- The workspace is a local shared clone, not a linked git worktree: a linked
  worktree keeps its admin files in the original `.git`, which the sandbox makes
  read-only, so the agent could not commit. The clone keeps every git write
  inside the writable workspace; merge back with the printed `fetch` command.
- Orchestrator children still share the one runner workspace, so sandboxed
  runs **serialize** them: the engine clamps `max_children` to 1 and runs one
  child at a time. Per-child workspaces are the next structural step; until
  then this is enforced rather than left to `--max-children` discipline.
- The runner validates a branch; it does not review code. A human or the
  coordinator still reads the diff.
- It starts from `origin/<default>`, so uncommitted work is excluded even with
  `--allow-dirty`; the checkout itself is left exactly as it was.

## Related

- [GitHub safe work skill](skills.md#safe-repository-work)
- [llama.cpp upgrade procedure](llama-upgrade.md)
