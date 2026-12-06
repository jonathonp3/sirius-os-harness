#!/usr/bin/env python3
"""Agent-turn reasoning benchmark for the worker pool.

The model gets real repository files through read_file/grep, may propose
edit_file changes, and may run a small safe command. All mutations happen in a
temporary copy of the repository.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from worker_pool import Pool, load_config  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

SYSTEM = (
    "You are an autonomous coding agent working in the user's repository. "
    "Read files before changing them. Use the provided tools. Make small, "
    "correct edits and keep the existing style. Never invent file contents. "
    "When the task is done, give a short summary of what changed and how to test it."
)

TOOLS = [
    {
        "type": "function",
        "function": {
            "name": "read_file",
            "description": "Read a UTF-8 file from the repository.",
            "parameters": {
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "grep",
            "description": "Search repository files with a regular expression.",
            "parameters": {
                "type": "object",
                "properties": {"pattern": {"type": "string"}, "path": {"type": "string"}},
                "required": ["pattern"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "edit_file",
            "description": "Replace an exact string in a repository file.",
            "parameters": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "old": {"type": "string"},
                    "new": {"type": "string"},
                },
                "required": ["path", "old", "new"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "run",
            "description": "Run python3 -m py_compile or git diff in the temporary worktree.",
            "parameters": {
                "type": "object",
                "properties": {"command": {"type": "string"}},
                "required": ["command"],
            },
        },
    },
]

SESSIONS = [
    (
        "plugin-mcp",
        "In crates/harness-engine/src/plugins.rs, explain how managed MCP ownership and pruning works. "
        "Then propose one small safe improvement to the registry fallback and say exactly how you would test it.",
        ["crates/harness-engine/src/plugins.rs", "crates/harness-engine/src/paths.rs"],
    ),
    (
        "pool-oversubscription",
        "Review scripts/worker-pool/worker_pool.py for single-slot oversubscription in dispatch_many. "
        "Implement a minimal fix in this temporary worktree, then run python3 -m py_compile on the file.",
        ["scripts/worker-pool/worker_pool.py"],
    ),
    (
        "path-audit",
        "Search the repository for old namespace and config-path references. Report any remaining migration gaps, "
        "and edit only if you find a clear bug in scripts/worker-pool/worker_pool.py.",
        ["scripts/worker-pool/worker_pool.py", "docs/prerequisites.md"],
    ),
    (
        "prerequisites-audit",
        "Audit docs/prerequisites.md against the current repo paths and service names. "
        "Report missing or stale commands, then make a minimal documentation edit if needed.",
        ["docs/prerequisites.md", "docs/install.md"],
    ),
    (
        "migration-tests",
        "Read crates/harness-engine/src/paths.rs and propose tests for the one-time legacy migration. "
        "Do not edit production code; explain the exact assertions and edge cases.",
        ["crates/harness-engine/src/paths.rs"],
    ),
]

COPY_FILES = [
    "README.md",
    "docs/prerequisites.md",
    "docs/install.md",
    "scripts/worker-pool/worker_pool.py",
    "crates/harness-engine/src/plugins.rs",
    "crates/harness-engine/src/paths.rs",
]


def prepare_workspace() -> Path:
    directory = Path(tempfile.mkdtemp(prefix="worker-agent-bench-"))
    for relative in COPY_FILES:
        source = ROOT / relative
        if not source.is_file():
            continue
        target = directory / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)
    return directory


def read_file(workspace: Path, path: str) -> str:
    target = (workspace / path).resolve()
    if not str(target).startswith(str(workspace.resolve())) or not target.is_file():
        return f"error: file not found: {path}"
    lines = target.read_text(encoding="utf-8", errors="replace").splitlines()
    body = "\n".join(lines[:2000])
    return body + (f"\n... (truncated: {len(lines)} lines)" if len(lines) > 2000 else "")


def grep(workspace: Path, pattern: str, path: str | None) -> str:
    target = workspace / (path or ".")
    command = ["grep", "-RIn", "-E", pattern, str(target)]
    result = subprocess.run(command, capture_output=True, text=True, timeout=20)
    lines = result.stdout.splitlines()[:200]
    return "\n".join(lines) or "(no matches)"


def edit_file(workspace: Path, path: str, old: str, new: str) -> str:
    target = (workspace / path).resolve()
    if not str(target).startswith(str(workspace.resolve())) or not target.is_file():
        return f"error: file not found: {path}"
    text = target.read_text(encoding="utf-8")
    if old not in text:
        return "error: old string not found"
    target.write_text(text.replace(old, new, 1), encoding="utf-8")
    return f"edited {path}"


def run_command(workspace: Path, command: str) -> str:
    command = command.strip()
    if command.startswith("python3 -m py_compile "):
        args = shlex.split(command)
    elif command.startswith("git diff"):
        args = shlex.split(command)
    else:
        return "error: command not allowed in benchmark"
    result = subprocess.run(args, cwd=workspace, capture_output=True, text=True, timeout=30)
    return (result.stdout + result.stderr).strip()[:4000]


def execute_tool(workspace: Path, name: str, arguments: dict[str, Any]) -> str:
    if name == "read_file":
        return read_file(workspace, str(arguments.get("path") or ""))
    if name == "grep":
        return grep(workspace, str(arguments.get("pattern") or ""), arguments.get("path"))
    if name == "edit_file":
        return edit_file(workspace, str(arguments.get("path") or ""), str(arguments.get("old") or ""), str(arguments.get("new") or ""))
    if name == "run":
        return run_command(workspace, str(arguments.get("command") or ""))
    return f"error: unknown tool {name}"


def run_session(
    pool: Pool,
    name: str,
    task: str,
    max_turns: int,
    max_tokens: int,
    session_id: str | None = None,
) -> dict[str, Any]:
    workspace = prepare_workspace()
    messages: list[dict[str, Any]] = [
        {"role": "system", "content": SYSTEM},
        {"role": "user", "content": task},
    ]
    turns: list[dict[str, Any]] = []
    final_content = ""
    try:
        for turn in range(max_turns):
            started = time.perf_counter()
            result = pool.dispatch(
                "",
                messages=messages,
                tools=TOOLS,
                task_class="reasoning",
                max_tokens=max_tokens,
                thinking=True,
                reasoning_effort="high",
                session_id=session_id,
            )
            turns.append({
                "turn": turn,
                "ok": result.get("ok"),
                "finish_reason": result.get("finish_reason"),
                "truncated": result.get("truncated"),
                "thinking": result.get("thinking"),
                "reasoning_chars": result.get("reasoning_chars"),
                "answer_chars": result.get("answer_chars"),
                "reasoning_tokens_est": result.get("reasoning_tokens_est"),
                "answer_tokens_est": result.get("answer_tokens_est"),
                "completion_tokens": result.get("completion_tokens"),
                "prompt_tokens_actual": result.get("prompt_tokens_actual"),
                "predicted_tokens_actual": result.get("predicted_tokens_actual"),
                "prompt_per_second": result.get("prompt_per_second"),
                "predicted_per_second": result.get("predicted_per_second"),
                "cache_tokens": result.get("cache_tokens"),
                "draft_accepted": result.get("draft_accepted"),
                "duration_s": round(time.perf_counter() - started, 3),
                "tool_calls": len(result.get("tool_calls") or []),
            })
            if not result.get("ok"):
                turns[-1]["error"] = result.get("error")
                break
            tool_calls = result.get("tool_calls") or []
            assistant: dict[str, Any] = {
                "role": "assistant",
                "content": result.get("content") or "",
            }
            if tool_calls:
                assistant["tool_calls"] = tool_calls
            messages.append(assistant)
            if not tool_calls:
                final_content = result.get("content") or ""
                break
            for call in tool_calls:
                function = call.get("function") or {}
                arguments = function.get("arguments") or "{}"
                try:
                    parsed = json.loads(arguments) if isinstance(arguments, str) else arguments
                except json.JSONDecodeError:
                    parsed = {}
                output = execute_tool(workspace, str(function.get("name") or ""), parsed)
                messages.append({
                    "role": "tool",
                    "tool_call_id": call.get("id") or f"call-{turn}",
                    "content": output,
                })
        return {
            "session": name,
            "session_id": session_id,
            "turns": turns,
            "workspace": str(workspace),
            "completed": bool(turns and turns[-1].get("ok")),
            "final_content_sha256": hashlib.sha256(final_content.encode("utf-8")).hexdigest(),
        }
    finally:
        shutil.rmtree(workspace, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--max-turns", type=int, default=6)
    parser.add_argument("--max-tokens", type=int, default=3000)
    parser.add_argument("--reps", type=int, default=1, help="repeat the stable prompt set")
    parser.add_argument("--session", action="append", choices=[name for name, _, _ in SESSIONS])
    parser.add_argument("--output", help="write JSON results here")
    args = parser.parse_args()
    selected = [item for item in SESSIONS if not args.session or item[0] in args.session]
    pool = Pool(load_config())
    reps = max(1, args.reps)
    results = [
        run_session(
            pool,
            name,
            task,
            args.max_turns,
            args.max_tokens,
            session_id=f"bench-{name}-{rep}",
        )
        for rep in range(reps)
        for name, task, _ in selected
    ]
    payload = {"reps": reps, "sessions": results}
    text = json.dumps(payload, indent=2)
    print(text)
    if args.output:
        Path(args.output).write_text(text + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
