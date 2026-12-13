---
name: github-safe-work
display-name: GitHub Safe Work
description: Use whenever a task changes code in a git repository or GitHub project, in chat or orchestrator mode. Isolates work in a worktree and agent branch, keeps commits small and tested, and never pushes to main, force-pushes, or merges without explicit approval.
---

# GitHub Safe Work

The user's checkout is their work, not scratch space. Every code change goes
into an isolated worktree on a new branch, is tested there, and is handed back
as a reviewable branch. Nothing lands on the user's branch or `main` without an
explicit instruction in this conversation.

When a human runs `sirius-runner`, it has already created the isolated
workspace, pointed you at it and confined bash to it; do not create another
worktree and do not try to reach the original checkout. Commit on the branch it
gave you.

## Non-negotiables

1. Never edit, commit, reset, checkout, clean, or stash in the user's existing
   checkout. Work in a worktree created for this task.
2. Never commit or push to `main`, `master`, or the user's current branch.
3. Never force-push, rewrite history, delete branches, tag, release, or merge.
4. Never run `git clean -fdx`, `git reset --hard`, or `git checkout -- .`.
5. Never change CI secrets, workflow permissions, deployment config, or
   repository settings unless the user explicitly asked for that change.
6. One task = one branch. Do not mix unrelated fixes, formatting, dependency
   upgrades, or generated files into the branch.
7. Do not claim success without running the repository's tests or build.
8. Stop and ask when a stop condition below applies.

## 1. Inspect before touching

```bash
git rev-parse --show-toplevel
git status --porcelain
git branch --show-current
git remote -v
git symbolic-ref refs/remotes/origin/HEAD 2>/dev/null || echo "no origin HEAD"
```

Record the repository root, default branch and whether the user's checkout is
dirty. **A dirty checkout is never an invitation to clean it**; it is a reason
to leave it alone and to base the worktree on `origin/<default>` instead.

## 2. Create the isolated workspace

Prefer the enforced tools when the `repo-guard` plugin is installed:

```text
plugin__repo_preflight   {repo}          inspect first, never edits
plugin__worktree_create  {repo, task}    worktree + agent/* branch
plugin__worktree_status  {worktree}      branch, dirty files, commits, diffstat
plugin__worktree_finish  {worktree}      remove a clean, reviewed worktree
```

They refuse unfinished merges/rebases, non-`agent/*` branches and dirty
removals, and they never push, merge or delete branches. If the plugin is not
available, run the equivalent commands below.

```bash
repo="$(git rev-parse --show-toplevel)"
base="$(basename "$repo")"
slug="<short task slug>"
worktree="$HOME/agent-worktrees/$base/$slug-$RANDOM"
git -C "$repo" fetch origin
git -C "$repo" worktree add "$worktree" -b "agent/$slug-$RANDOM" "origin/<default>"
cd "$worktree"
```

- If `origin` is absent, branch from the current commit **in a worktree**, never
  in place.
- If the repository is not a git repo, copy it to a scratch directory and say so
  rather than creating a repository in the user's folder.
- Use plain `agent/<slug>` branch names; do not reuse a branch that contains
  someone else's commits.

## 3. Write the scope before the code

State, in the chat:

- the files you expect to touch;
- the acceptance criteria;
- the exact test/build commands you will run;
- anything explicitly out of scope.

If the task is ambiguous, ask before editing. Do not guess at broad refactors.

## 4. Implement in small, tested steps

- Read the files before editing them; follow the repository's existing style.
- Keep commits small and thematic. Each commit must build or pass the tests that
  cover it.
- Add or update tests for behaviour changes. Do not delete failing tests to
  make the suite green.
- Do not commit build output, caches, vendored dependencies, `.env` files,
  secrets, credentials, or editor state.
- Do not reformat files you did not otherwise need to change.
- If a fix reveals an unrelated bug, note it and leave it out of this branch
  unless the user includes it.

Suggested commit shape:

```text
fix(<area>): <what changed and why>
test(<area>): cover <behaviour>
```

## 5. Verify, then publish only the branch

```bash
git diff --stat origin/<default>...HEAD
<repo build/test/lint command>
```

Run the exact commands listed in the scope. If a test fails:

- fix the change if it is in scope, at most twice; then stop and report; or
- report the failure and the smallest reproduction, and leave the branch
  unmerged.

`sirius-runner --push` / `--pr` is the supported publisher: it validates first,
pushes only the agent branch, and opens a draft PR. Never merge or mark it ready.
If you are working without the runner, the agent may push **only its own branch**,
after explicit approval:

```bash
git push -u origin agent/<slug>
```

Push, draft PR creation (`gh pr create --draft`), review requests, and merging
are separate approvals. Ask for the push if the user has not already asked for
it. Never merge, mark ready, or auto-merge.

## 6. Hand back a reviewable result

Report:

- branch name and worktree path;
- commits (`git log --oneline origin/<default>..HEAD`);
- `git diff --stat`;
- tests and their exact result;
- known gaps or risks;
- the integration command for a human:

```bash
git checkout <default>
git merge --ff-only agent/<slug>
```

Leave the worktree in place for review. Remove it only after the user confirms
the branch is merged or abandoned:

```bash
cd "$repo"
git worktree remove "$worktree"
git branch -D agent/<slug>   # only when the user asks, and only if unpushed
```

## Orchestrator mode

Delegation does not relax any rule above. The coordinator owns integration.

1. Create one worktree and one `agent/*` branch per child that writes code,
   using `plugin__worktree_create` when available. Pass the absolute worktree
   path in the child's task. Different children must never share a worktree or
   a branch.

   In a `sirius-runner` sandboxed run the engine already creates a separate
   workspace for every child. The coordinator is read-only there: delegate,
   read the results, and let the runner integrate the child branches. Do not
   create branches or worktrees in the runner workspace yourself.

   The engine journals plans, spawns and child results under
   `~/.config/sirius-harness/agent-runs/sessions/<id>/`. After a context reset,
   resume the same session: the journal block is in your system prompt and the
   full reports are on disk. Continue from it instead of re-running completed
   tasks.
2. Children that only read, search, plan, or review do not need a worktree; give
   them the path read-only.
3. Never let two children edit the same file at once. If separate worktrees are
   not practical, run the writers sequentially.
4. Children commit to their own branch. They do not push, merge, or open PRs.
5. The coordinator reviews each child's diff, cherry-picks or merges the
   accepted work into one integration branch, resolves conflicts itself, then
   runs the full test suite on the integrated result.
6. Only the coordinator may ask to push the integration branch and open a draft
   PR. If a child's result is rejected, delete only that child's branch.
7. Report per-child status: accepted, rejected, or needs human review.

## Chat mode / no local model

The same isolation applies to a single agent, a remote model, or a local model:
worktree, branch, tests, no push to `main`, no merge. Mode changes how the work
is split, not the safety rules.

## Stop conditions — ask instead of proceeding

- The user's checkout has uncommitted changes you would need to touch.
- A merge conflict, detached HEAD, or missing remote blocks a safe branch.
- Tests fail twice and the fix is outside the agreed scope.
- The task requires deleting data, force-pushing, rewriting history, or
  changing permissions, secrets, CI, or deployment.
- Credentials, tokens, or private keys appear in the working tree.
- The request would modify a repository other than the one named.
- The task is too vague to state files and acceptance criteria.

## Do not

- Do not "quickly fix" something directly in the user's checkout.
- Do not use `git add -A` without reading what it includes.
- Do not push a branch you did not create yourself.
- Do not hide test failures or truncate their output.
- Do not leave the workspace in a state the user cannot undo with one command.
