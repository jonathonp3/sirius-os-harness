#!/usr/bin/env python3
"""Compare tool-call reliability across two OpenAI-compatible inference engines.

Example:
  scripts/compare-toolcall-engines.py \
    --a http://127.0.0.1:8080 --a-name llama.cpp \
    --b http://192.168.50.192:8090 --b-name Strata \
    --iterations 3

The prompt asks the model to call read_file. A result is malformed when there
is no tool call, the arguments are not JSON, required fields are missing, or a
field has the wrong type.
"""
from __future__ import annotations

import argparse
import json
import time
import urllib.error
import urllib.request
from collections import Counter
from typing import Any

TOOLS = [{
    "type": "function",
    "function": {
        "name": "read_file",
        "description": "Read a text file from the workspace.",
        "parameters": {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "offset": {"type": "integer"},
                "limit": {"type": "integer"},
            },
            "required": ["path"],
            "additionalProperties": False,
        },
    },
}]

PROMPT = (
    "Use the read_file tool to read README.md. Call exactly one tool with a JSON "
    "object containing the path. Do not answer with prose."
)


def request(url: str, payload: dict[str, Any] | None = None, headers: dict[str, str] | None = None,
            timeout: float = 180.0) -> Any:
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, headers={"Content-Type": "application/json", **(headers or {})})
    with urllib.request.urlopen(req, timeout=timeout) as response:
        return json.loads(response.read().decode("utf-8"))


def model_name(base: str) -> str:
    try:
        data = request(base.rstrip("/") + "/v1/models", timeout=10)
        models = data.get("data") or data.get("models") or []
        if models:
            first = models[0]
            return first.get("id") or first.get("name") or ""
    except Exception:
        pass
    return ""


def validate_call(call: dict[str, Any]) -> str | None:
    function = call.get("function") or {}
    if function.get("name") != "read_file":
        return f"unexpected tool {function.get('name')!r}"
    arguments = function.get("arguments")
    if not isinstance(arguments, str):
        return "arguments is not a JSON string"
    try:
        value = json.loads(arguments)
    except json.JSONDecodeError:
        return "arguments is not valid JSON"
    if not isinstance(value, dict):
        return "arguments is not an object"
    if not isinstance(value.get("path"), str) or not value["path"].strip():
        return "missing or invalid path"
    for key in ("offset", "limit"):
        if key in value and (not isinstance(value[key], int) or isinstance(value[key], bool)):
            return f"{key} is not an integer"
    extra = set(value) - {"path", "offset", "limit"}
    if extra:
        return f"unknown fields: {sorted(extra)}"
    return None


def run_endpoint(name: str, base: str, model: str, iterations: int, headers: dict[str, str],
                 verbose: bool) -> dict[str, Any]:
    url = base.rstrip("/") + "/v1/chat/completions"
    payload = {
        "model": model,
        "messages": [{"role": "user", "content": PROMPT}],
        "tools": TOOLS,
        "tool_choice": "auto",
        "temperature": 0,
        "max_tokens": 160,
    }
    results = []
    started = time.time()
    for index in range(iterations):
        try:
            response = request(url, payload, headers)
            message = ((response.get("choices") or [{}])[0].get("message") or {})
            calls = message.get("tool_calls") or []
            if not calls:
                results.append({"ok": False, "reason": "no tool call", "content": message.get("content")})
            else:
                reasons = [reason for call in calls if (reason := validate_call(call))]
                results.append({"ok": not reasons, "reason": "; ".join(reasons) or "ok",
                                "calls": calls})
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as error:
            results.append({"ok": False, "reason": f"request failed: {error}", "error": True})
        if verbose:
            print(f"{name} #{index + 1}: {json.dumps(results[-1], ensure_ascii=False)[:600]}")
    counts = Counter(item["reason"] for item in results)
    return {
        "name": name,
        "endpoint": base,
        "model": model,
        "iterations": iterations,
        "ok": sum(1 for item in results if item["ok"]),
        "malformed": sum(1 for item in results if not item["ok"] and not item.get("error")),
        "errors": sum(1 for item in results if item.get("error")),
        "reasons": dict(counts),
        "elapsed_s": round(time.time() - started, 2),
        "results": results,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--a", required=True, help="first endpoint base URL")
    parser.add_argument("--b", required=True, help="second endpoint base URL")
    parser.add_argument("--a-name", default="engine-a")
    parser.add_argument("--b-name", default="engine-b")
    parser.add_argument("--a-model", default="")
    parser.add_argument("--b-model", default="")
    parser.add_argument("--iterations", type=int, default=1)
    parser.add_argument("--header", action="append", default=[], metavar="NAME:VALUE")
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    headers = {}
    for raw in args.header:
        name, _, value = raw.partition(":")
        headers[name.strip()] = value.strip()
    rows = []
    for name, base, configured in ((args.a_name, args.a, args.a_model), (args.b_name, args.b, args.b_model)):
        model = configured or model_name(base)
        rows.append(run_endpoint(name, base, model, max(1, args.iterations), headers, args.verbose))
    if args.json:
        print(json.dumps(rows, indent=2, ensure_ascii=False))
    else:
        for row in rows:
            print(f"{row['name']:12s} {row['ok']}/{row['iterations']} valid  "
                  f"{row['malformed']} malformed  {row['errors']} request errors  "
                  f"{row['elapsed_s']}s  model={row['model']}")
            for reason, count in row["reasons"].items():
                if reason != "ok":
                    print(f"  {count}x {reason}")
    return 0 if all(row["malformed"] == 0 and row["errors"] == 0 for row in rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
