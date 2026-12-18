# GitHub workflow: validated branch to draft PR

`sirius-runner` can publish a **validated** agent branch and open a **draft**
pull request. It never pushes `main`, force-pushes, marks a PR ready, or
merges. Publishing is opt-in:

```bash
sirius-runner ... --push            # push the validated branch only
sirius-runner ... --push --pr       # push and open a draft PR
```

## One-time setup

```bash
gh auth login
gh auth status
git remote -v                       # origin must point at github.com
```

For HTTPS remotes, `gh auth setup-git` installs the credential helper. SSH
remotes use the normal SSH key.

Desktop apps have a separate repository allowlist. Vega, Lyra, Altair and Deneb
only run `git add`, `git commit` and `git push` inside repositories listed under
**Settings → Git permissions**. That list is shared across the four apps and is
independent of GitHub authentication: the allowlist does not store tokens, and
GitHub credentials still come from `gh auth` or SSH. See
[Permission profiles and repository Git access](permission-profiles.md#per-repository-git-writes).

## New project checklist

1. Create the repository on GitHub (empty, no README) or with `gh`:

   ```bash
   gh repo create my-project --private --source=. --remote=origin --push
   ```

2. Make sure `main` exists locally and remotely, and the checkout is clean:

   ```bash
   git status
   git push -u origin main
   ```

3. Add a `.gitignore` for build output (`target/`, `node_modules/`, `.venv/`).
   The runner rejects committed artifacts, but ignoring them keeps the branch
   and PR diff clean.

4. Give the runner a real test command. Without `--test`, validation still
   checks branches, commits and artifacts, but nothing proves behaviour.

## Run an agent and publish

```bash
sirius-runner \
  --repo ~/code/my-project \
  --task add-health-endpoint \
  --test "cargo test" \
  --push --pr \
  --pr-title "Add /health endpoint" \
  -- harness-desktop --registry ~/.config/harness-desktop/registry.json \
       --profile local-qwen4 --yes --workspace . \
       run "Add a /health endpoint with a test. Delegate to a subagent if useful." \
       --allow-write --allow-shell
```

Order matters: everything after `--` is the agent command; runner flags must
come before it.

## What the runner guarantees

- **Validation first.** Branch name, commits, artifact scan, clean tree and the
  test command must pass. A failed validation pushes nothing.
- **Branch only.** It pushes `HEAD:refs/heads/agent/<task>-<timestamp>` to the
  source checkout's `origin` URL. `main` is never a destination.
- **No force.** If the branch already exists remotely, the push fails; start a
  new task slug instead of forcing.
- **Draft PR only.** `gh pr create --draft` with base = the repository's default
  branch. The PR body contains the task, base, commit count, test command and
  diffstat.
- **No merge.** Merging, marking ready, auto-merge and review are human actions.

## What happens on each path

| Situation | Result |
|---|---|
| Validation fails | No push, no PR; workspace kept |
| `--push` only | Branch pushed; prints the branch and remote |
| `--pr` with non-GitHub origin | Error before push |
| `gh` missing or unauthenticated | Error before push |
| Push succeeds, PR creation fails | Branch remains; the error names the pushed branch |
| PR created | Prints the draft PR URL |

## Notes

- The runner uses the `origin` URL of the **source checkout**, not the
  workspace clone's local origin, so publishing goes to the real GitHub repo.
- `--pr` implies `--push`; you do not need both.
- The draft PR is deliberately not labeled or assigned. Add reviewers and
  labels yourself.
- Agent processes still cannot push. Only the runner's explicit `--push` /
  `--pr` publishes, after validation.

## Related

- [Running an agent in an isolated repository](repo-runner.md)
- [GitHub safe work skill](skills.md#safe-repository-work)
