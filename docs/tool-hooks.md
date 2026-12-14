# Tool hooks

User-level hooks run trusted local commands before or after a tool call. The
file is read when a session starts:

```text
~/.config/sirius-harness/hooks.json
```

```json
{
  "pre": [
    {
      "tool": "bash",
      "command": ["/home/me/bin/check-command"]
    }
  ],
  "post": [
    {
      "tool": "write_file|edit_file|patch",
      "extensions": ["rs"],
      "command": ["rustfmt", "--edition", "2021", "{path}"]
    },
    {
      "tool": "write_file",
      "extensions": ["ts", "tsx"],
      "command": ["prettier", "--write", "{path}"]
    }
  ]
}
```

## Matching

- `tool`: exact name, `*`, or a prefix such as `write_*`.
- `extensions`: optional list without dots.
- A hook with no `command` is ignored.

Placeholders in command arguments:

```text
{tool}       tool name
{path}       argument `path`, if present
{workspace}  active workspace
```

The same values are available as environment variables:

```text
HOOK_TOOL
HOOK_ARGUMENTS
HOOK_PATH
HOOK_WORKSPACE
```

## Pre hooks

Exit `2` denies the call; stderr is shown to the model. Any non-zero exit also
denies. Exit `0` allows it. A pre hook may rewrite arguments by printing:

```json
{"arguments":"{\"path\":\"src/main.rs\",\"content\":\"...\"}"}
```

The rewritten value must be valid JSON.

## Post hooks

Post hooks run after a successful tool call. A failure does not discard the
tool result; it appends a short `[hook ... exit N: stderr]` note.

Hooks run with a 10-second timeout and the workspace as working directory. They
are local trusted code with the user's permissions; do not load a hooks file
from an untrusted repository.
