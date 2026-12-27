# Permission profiles

A permission profile separates three decisions that were previously mixed:

```text
sandbox   what the tools may touch
approval  when the user is asked
reviewer  who decides an approval (user or guardian)
```

The active profile is stored in:

```text
~/.config/sirius-harness/permission-profile
```

or selected with `HARNESS_PERMISSION_PROFILE`.

## Built-ins

| Profile | Sandbox | Approval | Reviewer |
|---|---|---|---|
| `read-only` | read-only | on-request | user |
| `auto` | workspace-write | on-request | guardian |
| `workspace-write` | workspace-write | on-request | user |
| `full-access` | danger-full-access | never | user |

Server API:

```text
GET  /api/permission-profile
POST /api/permission-profile   {"name":"auto"}
```

## Vega session controls

Vega exposes a session-level permission selector in **Settings → Agent**:
Read Only, Workspace write (the default), Accept edits, and Full Access.
Workspace write allows workspace edits and shell commands but blocks host
shell, MCP, and plugin tools. Accept edits adds a shell approval rule.
Full Access requires confirmation and is not saved across launches. Plan mode
still overrides the session permission with read-only behavior.

If you choose **Until done** for a tool approval, Vega now applies that choice
inside the engine for the rest of the run. It does not send an approval event
for each later shell call, and the chat shows one summary notice instead of one
`auto-approved` line per command. Those notices are display-only and are not
stored in the session or sent to the model.

## Guardian reviewer

With the `auto` profile, a destructive shell or edit action is reviewed by the
local model before execution:

```text
ALLOW
DENY: reason
```

The review runs sequentially before the action, so it does not consume a second
model slot. If the reviewer is uncertain, times out, or returns malformed text,
Harness falls back to the normal user approval flow.

The guardian is not a replacement for the user on irreversible operations; it is
a filter for routine dangerous commands.

## Limits

- Network access and writable-root lists are recorded in the profile but shell
  commands still run with the host user's authority.
- A profile is a policy layer, not an OS sandbox.
- Rollback is locked while a session is running or another Undo is pending.

## Per-repository Git writes

Git `add`, `commit` and `push` are separate from the named permission profile.
They only run in repositories the user has explicitly allowed, even when another
profile would otherwise permit shell commands. The allowlist lives at:

```text
~/.config/sirius-harness/git-repositories
```

One canonical Git worktree root is stored per line. Manage it from **Settings →
Git permissions** in Vega, Altair, Deneb or Lyra. Permission applies immediately
to the next command and survives restarts and AppImage updates.

### Granting a repository

1. Open **Settings → Git permissions** in Vega, Altair, Deneb or Lyra.
2. Choose **Add repository…**.
3. Select any folder inside the Git checkout. Harness resolves the selection to
   the repository's worktree root.

The list is shared by all four apps: adding a repository in Lyra also allows it
in Vega, Altair and Deneb. The list starts empty. Remove a repository from the
same settings page to revoke it; the change takes effect on the next command.
No rebuild or app restart is needed, and you do not need to choose **Until
done** for each Git command.

### What is allowed

Inside an approved repository, commands made solely from these Git operations
can run without a shell approval prompt:

```text
git add
git commit
git push
```

They are blocked in every other repository, and the model receives an error
telling it to add the repository in **Settings → Git permissions**. Other shell
commands keep the active profile's normal approval behaviour unless permission
prompts are disabled in **Settings**. In Lyra, with **Accept edits (shell
approval)**, approved Git commands skip the prompt; ordinary shell commands
follow the shared permission-prompt setting. **Full Access** does not bypass the
repository check.

Commands that mix Git operations with other shell work keep the normal
approval flow instead of being auto-approved (unless permission prompts are
disabled). Subagents still cannot push.

`git -C <path>` is resolved before checking the allowlist, so a command cannot
use an allowed workspace to write another checkout. Destructive patterns such as
`git push --force` still go through the normal approval flow even inside an
allowed repository.

### Local models

Vega and Lyra use their local llama.cpp providers, but tool calls are executed by
the shared Harness engine. The repository check therefore applies identically to
local models: they may edit and run `git add` / `git commit` / `git push` only in
repositories on the allowlist. No model or provider setting grants Git write
access by itself.

### GitHub credentials

The allowlist decides which local repositories may run Git writes. GitHub
authentication is separate and uses the host's normal Git setup:

```bash
gh auth login
gh auth status
gh auth setup-git      # for HTTPS remotes
```

SSH remotes use the normal SSH key. If `git push` works in a terminal for that
repository, it will work from Vega or Lyra once the repository is allowed. The
allowlist does not store GitHub tokens.
