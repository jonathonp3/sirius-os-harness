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

`git -C <path>` is resolved before checking the allowlist, so a command cannot
use an allowed workspace to write another checkout. Destructive patterns such as
`git push --force` still go through the normal approval flow even inside an
allowed repository. All other shell commands keep their existing profile
behaviour.
