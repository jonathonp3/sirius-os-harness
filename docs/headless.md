# Headless runs

The shared `harness-desktop` backend can run one task without any GUI:

```bash
harness headless "Fix the failing tests and run the suite"
```

`headless` is a subcommand alias for `run`. The standalone install creates a
`harness` command that points at the same binary, so `harness` and
`harness-desktop` are interchangeable. If you call the full name, it is:

```bash
harness-desktop headless "Fix the failing tests and run the suite"
```

The command uses the same engine, sessions, provider profiles, skills, tool
policy, and permission handling as the GUI apps. It is useful for CI,
benchmarks, and scripted one-shot work.

## Options

The common global options come before the `headless` subcommand:

```bash
harness --profile deepseek-flash-latest \
  --workspace /path/to/repo \
  --data-dir /tmp/harness-run \
  --tool-policy full \
  --yes \
  headless "Fix the bug"
```

- `--profile`, `--registry`, `--endpoint`, `--model`: choose the provider
  configuration.
- `--workspace`: the repository the agent works in.
- `--data-dir`: session storage for this run.
- `--tool-policy`: `read-only`, `write`, or `full`.
- `--yes`: auto-approve destructive commands. Use this for unattended runs;
  without it, approval prompts can block.
- `--max-steps`, `--max-tokens`, `--temperature`, `--think`, `--max-depth`,
  `--max-children`. `--max-steps` defaults to 32 for `run`/`serve` and 16 for
  `workflow`; `--max-children` defaults to 12 and 4 respectively.
- `--plugins`, `--mcp`, `--allow-tools`, `--deny-tools`, `--mode`.

The `headless`/`run` command also supports `--resume <session-id>` and
`--fork <session-id>`.

## JSON event stream

Pass `--json` to emit newline-delimited JSON instead of human-readable output:

```bash
harness --workspace /path/to/repo --yes headless --json "Run the tests"
```

Each line is one JSON object. The schema is:

```json
{"type":"session","sessionId":"session-..."}
{"type":"status","phase":"step_start","step":1}
{"type":"thinking","text":"..."}
{"type":"text","text":"..."}
{"type":"usage","prompt":5120,"completion":84,"cached":0,"miss":5120,"hitRate":0.0}
{"type":"tool_call","tool":"bash","input":{"command":"pytest"}}
{"type":"tool_result","result":"..."}
{"type":"subagent","taskId":"...","state":"running","detail":"..."}
{"type":"notice","text":"..."}
{"type":"question","question":"...","details":"..."}
{"type":"final","sessionId":"session-...","text":"..."}
```

Notes:

- `text` events are streaming deltas; `final.text` contains the accumulated
  assistant answer.
- `tool_call.input` is the parsed JSON arguments when they are valid JSON,
  otherwise the raw argument string.
- `usage` is emitted once per model call; `cached` and `miss` partition
  `prompt`.
- `--json` writes only JSON to stdout. Diagnostics and fatal errors go to
  stderr, and a failed run exits non-zero. A `final` event can still be
  emitted with partial content on failure, so check the exit code.
- In JSON mode, interactive questions are emitted as `question` events but
  are not answered. The command is intended to run unattended with `--yes`
  or read-only/full tool policy.

The command is one-shot. Use `harness-desktop serve` for long-running HTTP
or SSE automation.
