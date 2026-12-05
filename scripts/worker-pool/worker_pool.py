#!/usr/bin/env python3
"""Host-side worker pool for the local harness machines.

Workers are inference-only. Every result is returned as an unverified draft;
the Host remains responsible for tool execution and verification.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import socket
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any


CONFIG_ENV = "WORKER_POOL_CONFIG"

DEFAULT_CLASS_MAX_TOKENS = {
    "bulk": 256,
    "draft": 512,
    "reasoning": 2048,
    "review": 2048,
    "planning": 1024,
    "verify": 1024,
}

DEFAULT_CONFIG: dict[str, Any] = {
    "workers": [
        {
            "id": "host-9b",
            "endpoint": "http://127.0.0.1:8080",
            "model": "Qwen3.8-9B-Q4_K_M",
            "classes": ["planning", "verify"],
            "slots": 1,
        },
        {
            "id": "pc2-4b",
            "endpoint": "http://192.168.50.192:8080",
            "model": "Qwen3.5-4B-Q4_K_M.gguf",
            "classes": ["bulk", "draft"],
            "slots": 4,
            "agent_endpoint": "http://192.168.50.192:8765",
        },
        {
            "id": "pc3-14b",
            "endpoint": "http://192.168.50.80:8080",
            "model": "Qwen3.5-14B-A3B",
            "classes": ["reasoning", "review"],
            "slots": 1,
            "agent_endpoint": "http://192.168.50.80:8765",
        },
    ],
    "discovery": {"enabled": True, "port": 8766, "query_port": 8764},
}


def config_path() -> Path:
    return Path(os.environ.get(CONFIG_ENV, "~/.config/worker-pool/workers.json")).expanduser()


def default_config() -> dict[str, Any]:
    return json.loads(json.dumps(DEFAULT_CONFIG))


def load_config() -> dict[str, Any]:
    path = config_path()
    if not path.is_file():
        raise RuntimeError(
            f"worker config not found: {path}; run `{Path(sys.argv[0]).name} init` first"
        )
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data.get("workers"), list) or not data["workers"]:
        raise RuntimeError("worker config must contain a non-empty workers list")
    return data


@dataclass
class Worker:
    id: str
    endpoint: str
    model: str
    classes: list[str]
    slots: int = 1
    api_key: str | None = None
    timeout: int = 900
    agent_endpoint: str | None = None

    @classmethod
    def from_dict(cls, value: dict[str, Any]) -> "Worker":
        return cls(
            id=str(value["id"]),
            endpoint=str(value["endpoint"]).rstrip("/"),
            model=str(value["model"]),
            classes=[str(item) for item in value.get("classes", [])],
            slots=max(1, int(value.get("slots", 1))),
            api_key=str(value["api_key"]) if value.get("api_key") else None,
            timeout=max(5, int(value.get("timeout", 900))),
            agent_endpoint=str(value["agent_endpoint"]).rstrip("/") if value.get("agent_endpoint") else None,
        )

    @classmethod
    def from_announcement(cls, value: dict[str, Any]) -> "Worker":
        model_endpoint = str(value.get("model_endpoint") or "").rstrip("/")
        agent_endpoint = str(value.get("endpoint") or "").rstrip("/")
        if not model_endpoint or not agent_endpoint:
            raise ValueError("announcement lacks model_endpoint or endpoint")
        return cls(
            id=str(value["worker_id"]),
            endpoint=model_endpoint,
            model=str(value.get("model") or ""),
            classes=[str(item) for item in value.get("classes", [])],
            slots=max(1, int(value.get("slots", 1))),
            agent_endpoint=agent_endpoint,
        )

    def agent_request(
        self,
        path: str,
        payload: dict[str, Any] | None = None,
        method: str = "GET",
        timeout: int = 8,
    ) -> dict[str, Any]:
        if not self.agent_endpoint:
            raise RuntimeError("worker has no lease agent")
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        request = urllib.request.Request(
            f"{self.agent_endpoint}{path}",
            data=json.dumps(payload).encode("utf-8") if payload is not None else None,
            headers=headers,
            method=method,
        )
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as error:
            detail = error.read().decode("utf-8", "replace")
            raise RuntimeError(f"agent HTTP {error.code}: {detail[:400]}") from error

    def acquire_lease(self, task_class: str, ttl_seconds: int = 300) -> str:
        result = self.agent_request(
            "/v1/lease",
            {"class": task_class, "ttl_seconds": ttl_seconds},
            method="POST",
        )
        lease = result.get("lease") or {}
        lease_id = lease.get("id")
        if not lease_id:
            raise RuntimeError("agent returned no lease id")
        return str(lease_id)

    def release_lease(self, lease_id: str) -> None:
        try:
            self.agent_request(f"/v1/lease/{lease_id}/release", {}, method="POST", timeout=3)
        except Exception:
            pass

    def health(self) -> dict[str, Any]:
        started = time.perf_counter()
        try:
            with urllib.request.urlopen(f"{self.endpoint}/health", timeout=4) as response:
                body = response.read().decode("utf-8", "replace")
            return {
                "ok": response.status == 200,
                "status": response.status,
                "latency_ms": round((time.perf_counter() - started) * 1000),
                "body": body[:200],
            }
        except Exception as error:
            return {
                "ok": False,
                "status": None,
                "latency_ms": round((time.perf_counter() - started) * 1000),
                "error": str(error),
            }

    def status(self) -> dict[str, Any]:
        if not self.agent_endpoint:
            return {"ok": True, "agent": False, "health": self.health()}
        try:
            capacity = self.agent_request("/v1/capacity", timeout=4)
            return {
                "ok": True,
                "agent": True,
                "capacity": capacity,
                "health": self.health(),
            }
        except Exception as error:
            return {
                "ok": False,
                "agent": True,
                "error": str(error),
                "health": self.health(),
            }

    def chat(
        self,
        prompt: str,
        *,
        system: str | None = None,
        max_tokens: int = 512,
        temperature: float = 0.0,
    ) -> dict[str, Any]:
        messages: list[dict[str, str]] = []
        if system:
            messages.append({"role": "system", "content": system})
        messages.append({"role": "user", "content": prompt})
        payload = {
            "model": self.model,
            "messages": messages,
            "max_tokens": max(1, max_tokens),
            "temperature": temperature,
            "chat_template_kwargs": {"enable_thinking": False},
        }
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        request = urllib.request.Request(
            f"{self.endpoint}/v1/chat/completions",
            data=json.dumps(payload).encode("utf-8"),
            headers=headers,
            method="POST",
        )
        started = time.perf_counter()
        with urllib.request.urlopen(request, timeout=self.timeout) as response:
            body = json.loads(response.read().decode("utf-8"))
        elapsed = time.perf_counter() - started
        choice = (body.get("choices") or [{}])[0]
        message = choice.get("message") or {}
        return {
            "content": message.get("content") or "",
            "reasoning_content": message.get("reasoning_content") or "",
            "finish_reason": choice.get("finish_reason"),
            "usage": body.get("usage") or {},
            "timings": body.get("timings") or {},
            "duration_s": round(elapsed, 3),
        }


class Pool:
    def __init__(self, config: dict[str, Any]) -> None:
        self.static_workers = [Worker.from_dict(value) for value in config["workers"]]
        self.discovered: dict[str, tuple[dict[str, Any], float]] = {}
        self.dynamic_lock = threading.RLock()
        self.semaphores = {
            worker.id: threading.Semaphore(worker.slots) for worker in self.static_workers
        }
        self.active_jobs: dict[str, int] = {}
        discovery = config.get("discovery") or {}
        self.discovery_enabled = bool(discovery.get("enabled", True))
        self.discovery_port = int(discovery.get("port", 8766))
        self.discovery_query_port = int(discovery.get("query_port", 8764))
        self.discovery_targets: list[tuple[str, int]] = []
        for worker in self.static_workers:
            host = urllib.parse.urlparse(worker.endpoint).hostname
            if host:
                self.discovery_targets.append((host, self.discovery_query_port))
        self.class_max_tokens = {
            **DEFAULT_CLASS_MAX_TOKENS,
            **{
                str(key): max(1, int(value))
                for key, value in (config.get("class_max_tokens") or {}).items()
            },
        }
        self.log_path = Path(
            os.environ.get(
                "WORKER_POOL_LOG",
                "~/.local/state/worker-pool/jobs.jsonl",
            )
        ).expanduser()
        self.log_lock = threading.Lock()
        if self.discovery_enabled:
            threading.Thread(target=self._discovery_loop, daemon=True).start()

    def _discovery_loop(self) -> None:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            sock.bind(("", self.discovery_port))
            sock.settimeout(1.0)
        except OSError:
            return
        last_query = 0.0
        while True:
            try:
                now = time.monotonic()
                if now - last_query > 2:
                    query = json.dumps({"type": "sirius-worker-query"}).encode("utf-8")
                    try:
                        sock.sendto(query, ("255.255.255.255", self.discovery_query_port))
                    except OSError:
                        pass
                    for target in self.discovery_targets:
                        try:
                            sock.sendto(query, target)
                        except OSError:
                            pass
                    last_query = now
                data, _ = sock.recvfrom(65535)
                value = json.loads(data.decode("utf-8"))
                if value.get("type") != "sirius-worker-announce":
                    continue
                worker_id = str(value.get("worker_id") or "")
                if not worker_id:
                    continue
                with self.dynamic_lock:
                    self.discovered[worker_id] = (value, time.monotonic())
            except socket.timeout:
                continue
            except Exception:
                continue

    def current_workers(self) -> list[Worker]:
        with self.dynamic_lock:
            now = time.monotonic()
            discovered = {
                key: value
                for key, value in self.discovered.items()
                if now - value[1] < 30
            }
            self.discovered = discovered
            merged = {worker.id: worker for worker in self.static_workers}
            for worker_id, (announcement, _) in discovered.items():
                try:
                    merged[worker_id] = Worker.from_announcement(announcement)
                except Exception:
                    continue
            return list(merged.values())

    def semaphore_for(self, worker: Worker) -> threading.Semaphore:
        with self.dynamic_lock:
            semaphore = self.semaphores.get(worker.id)
            if semaphore is None:
                semaphore = threading.Semaphore(worker.slots)
                self.semaphores[worker.id] = semaphore
            return semaphore

    def wait_for_discovery(self, seconds: float = 2.0) -> bool:
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            with self.dynamic_lock:
                if self.discovered:
                    return True
            time.sleep(0.1)
        return False

    def max_tokens_for(self, task_class: str, requested: int | None) -> int:
        if requested is not None:
            return max(1, int(requested))
        return self.class_max_tokens.get(task_class, 512)

    def log_job(self, result: dict[str, Any]) -> None:
        """Append a compact, worker-keyed record for accuracy analysis."""
        record = {
            key: result.get(key)
            for key in (
                "job_id",
                "ok",
                "worker",
                "class",
                "model",
                "max_tokens",
                "finish_reason",
                "truncated",
                "duration_s",
                "error",
            )
        }
        try:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            with self.log_lock, self.log_path.open("a", encoding="utf-8") as handle:
                handle.write(json.dumps(record, ensure_ascii=False) + "\n")
        except Exception:
            pass

    def choose(self, task_class: str, worker_id: str | None = None) -> Worker:
        workers = self.current_workers()
        if worker_id:
            worker = next((item for item in workers if item.id == worker_id), None)
            if worker is None:
                self.wait_for_discovery(6.0)
                workers = self.current_workers()
                worker = next((item for item in workers if item.id == worker_id), None)
            if worker is None:
                raise ValueError(f"unknown worker: {worker_id}")
            return worker
        candidates = [worker for worker in workers if task_class in worker.classes]
        if not candidates:
            raise ValueError(
                f"no worker advertises class {task_class!r}; "
                f"classes: {sorted({item for worker in workers for item in worker.classes})}"
            )
        # Spread work across equal-capability workers; prefer the least loaded.
        return min(candidates, key=lambda worker: (
            self.active_jobs.get(worker.id, 0) / max(1, worker.slots),
            -worker.slots,
        ))

    def dispatch(
        self,
        prompt: str,
        *,
        task_class: str = "bulk",
        worker_id: str | None = None,
        system: str | None = None,
        max_tokens: int | None = None,
    ) -> dict[str, Any]:
        job_id = uuid.uuid4().hex
        worker = self.choose(task_class, worker_id)
        with self.dynamic_lock:
            self.active_jobs[worker.id] = self.active_jobs.get(worker.id, 0) + 1
        limit = self.max_tokens_for(task_class, max_tokens)
        started = time.perf_counter()
        try:
            with self.semaphore_for(worker):
                lease_id: str | None = None
                try:
                    if worker.agent_endpoint:
                        lease_id = worker.acquire_lease(task_class, ttl_seconds=300)
                    result = worker.chat(
                        prompt, system=system, max_tokens=limit
                    )
                    output = {
                        "job_id": job_id,
                        "ok": True,
                        "worker": worker.id,
                        "endpoint": worker.endpoint,
                        "model": worker.model,
                        "class": task_class,
                        "agent": bool(worker.agent_endpoint),
                        "max_tokens": limit,
                        "truncated": result.get("finish_reason") == "length",
                        "verified": False,
                        "gate": "unverified",
                        **result,
                        "duration_s": round(time.perf_counter() - started, 3),
                    }
                except Exception as error:
                    output = {
                        "job_id": job_id,
                        "ok": False,
                        "worker": worker.id,
                        "endpoint": worker.endpoint,
                        "model": worker.model,
                        "class": task_class,
                        "agent": bool(worker.agent_endpoint),
                        "max_tokens": limit,
                        "truncated": None,
                        "verified": False,
                        "gate": "unverified",
                        "error": str(error),
                        "duration_s": round(time.perf_counter() - started, 3),
                    }
                finally:
                    if lease_id and worker.agent_endpoint:
                        worker.release_lease(lease_id)
                self.log_job(output)
                return output
        finally:
            with self.dynamic_lock:
                self.active_jobs[worker.id] = max(0, self.active_jobs.get(worker.id, 1) - 1)

    def dispatch_many(self, jobs: list[dict[str, Any]]) -> list[dict[str, Any]]:
        if not jobs:
            return []
        workers = max(1, sum(worker.slots for worker in self.current_workers()))
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as executor:
            futures = [
                executor.submit(
                    self.dispatch,
                    str(job.get("prompt") or ""),
                    task_class=str(job.get("class") or "bulk"),
                    worker_id=job.get("worker"),
                    system=job.get("system"),
                    max_tokens=job.get("max_tokens"),
                )
                for job in jobs
            ]
            return [future.result() for future in futures]

    def list_workers(self, check_health: bool = True) -> list[dict[str, Any]]:
        return [
            {
                "id": worker.id,
                "endpoint": worker.endpoint,
                "agent_endpoint": worker.agent_endpoint,
                "model": worker.model,
                "classes": worker.classes,
                "slots": worker.slots,
                **({"status": worker.status()} if check_health else {}),
            }
            for worker in self.current_workers()
        ]


def write_default_config() -> Path:
    path = config_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        return path
    path.write_text(json.dumps(default_config(), indent=2) + "\n", encoding="utf-8")
    return path


def emit(value: Any) -> None:
    print(json.dumps(value, ensure_ascii=False, indent=2))


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Host-side worker pool")
    parser.add_argument("command", choices=["init", "workers", "dispatch", "dispatch-many", "mcp"])
    parser.add_argument("--config", help="path to workers.json")
    parser.add_argument("--class", dest="task_class", default="bulk")
    parser.add_argument("--worker")
    parser.add_argument("--prompt")
    parser.add_argument("--system")
    parser.add_argument("--max-tokens", type=int)
    parser.add_argument("--json", help="JSON file containing a jobs array for dispatch-many")
    args = parser.parse_args(argv)
    if args.config:
        os.environ[CONFIG_ENV] = args.config

    if args.command == "init":
        emit({"config": str(write_default_config())})
        return 0
    if args.command == "mcp":
        return mcp_main()

    try:
        pool = Pool(load_config())
        if args.command == "workers":
            pool.wait_for_discovery(6.0)
            emit({"workers": pool.list_workers()})
        elif args.command == "dispatch":
            if not args.prompt:
                raise SystemExit("dispatch requires --prompt")
            emit(pool.dispatch(
                args.prompt,
                task_class=args.task_class,
                worker_id=args.worker,
                system=args.system,
                max_tokens=args.max_tokens,
            ))
        elif args.command == "dispatch-many":
            if args.json:
                jobs = json.loads(Path(args.json).read_text(encoding="utf-8"))
            else:
                jobs = json.load(sys.stdin)
            emit(pool.dispatch_many(jobs))
    except Exception as error:
        emit({"ok": False, "error": str(error)})
        return 2
    return 0


TOOLS = [
    {
        "name": "workers_list",
        "description": "List worker endpoints, models, classes, slots, and health. Workers are inference-only and every result is unverified.",
        "inputSchema": {
            "type": "object",
            "properties": {"check_health": {"type": "boolean", "default": True}},
            "additionalProperties": False,
        },
    },
    {
        "name": "dispatch",
        "description": "Dispatch one prompt to a worker. Returns an unverified draft labeled with its worker. Do not treat it as verified.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": {"type": "string"},
                "class": {
                    "type": "string",
                    "enum": ["bulk", "draft", "reasoning", "review", "planning", "verify"],
                    "default": "bulk",
                },
                "worker": {"type": "string"},
                "system": {"type": "string"},
                "max_tokens": {"type": "integer"},
            },
            "required": ["prompt"],
            "additionalProperties": False,
        },
    },
    {
        "name": "dispatch_many",
        "description": "Dispatch independent prompts concurrently. Every result is an unverified draft; the Host must verify before accepting.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "jobs": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "prompt": {"type": "string"},
                            "class": {"type": "string"},
                            "worker": {"type": "string"},
                            "system": {"type": "string"},
                            "max_tokens": {"type": "integer"},
                        },
                        "required": ["prompt"],
                        "additionalProperties": False,
                    },
                }
            },
            "required": ["jobs"],
            "additionalProperties": False,
        },
    },
    {
        "name": "dispatch_pair",
        "description": "Convenience tool for exactly one bulk job and one reasoning job. Use this for a simple two-worker test; arguments are flat, not nested in a jobs array. Results are unverified drafts.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "bulk_prompt": {"type": "string"},
                "reasoning_prompt": {"type": "string"},
                "max_tokens": {"type": "integer"},
            },
            "required": ["bulk_prompt", "reasoning_prompt"],
            "additionalProperties": False,
        },
    },
]


def tool_result(value: Any, error: bool = False) -> dict[str, Any]:
    return {
        "content": [{"type": "text", "text": json.dumps(value, ensure_ascii=False)}],
        "isError": error,
    }


def response(request_id: Any, result: Any = None, error: dict[str, Any] | None = None) -> dict[str, Any]:
    message: dict[str, Any] = {"jsonrpc": "2.0", "id": request_id}
    if error:
        message["error"] = error
    else:
        message["result"] = result
    return message


def send(message: dict[str, Any]) -> None:
    sys.stdout.write(json.dumps(message, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def mcp_main() -> int:
    try:
        pool = Pool(load_config())
    except Exception as error:
        sys.stderr.write(f"worker-pool config error: {error}\n")
        return 2
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            request = json.loads(line)
        except json.JSONDecodeError:
            continue
        method = request.get("method")
        request_id = request.get("id")
        if method == "initialize":
            result = {
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "sirius-worker-pool", "version": "0.1"},
                "instructions": "Workers are inference-only. Results are unverified drafts; the Host owns tools and verification.",
            }
        elif method == "notifications/initialized":
            continue
        elif method == "tools/list":
            result = {"tools": TOOLS}
        elif method == "tools/call":
            params = request.get("params") or {}
            name = params.get("name")
            arguments = params.get("arguments") or {}
            try:
                if name == "workers_list":
                    pool.wait_for_discovery(4.0)
                    result = tool_result({"workers": pool.list_workers(bool(arguments.get("check_health", True)))})
                elif name == "dispatch":
                    result = tool_result(pool.dispatch(
                        str(arguments.get("prompt") or ""),
                        task_class=str(arguments.get("class") or "bulk"),
                        worker_id=arguments.get("worker"),
                        system=arguments.get("system"),
                        max_tokens=arguments.get("max_tokens"),
                    ))
                elif name == "dispatch_many":
                    result = tool_result(pool.dispatch_many(arguments.get("jobs") or []))
                elif name == "dispatch_pair":
                    result = tool_result(pool.dispatch_many([
                        {"prompt": str(arguments.get("bulk_prompt") or ""), "class": "bulk", "max_tokens": arguments.get("max_tokens")},
                        {"prompt": str(arguments.get("reasoning_prompt") or ""), "class": "reasoning", "max_tokens": arguments.get("max_tokens")},
                    ]))
                else:
                    result = tool_result({"error": f"unknown tool: {name}"}, True)
            except Exception as error:
                result = tool_result({"error": str(error)}, True)
        else:
            send(response(request_id, error={"code": -32601, "message": "method not found"}))
            continue
        sys.stdout.write(json.dumps(response(request_id, result), ensure_ascii=False) + "\n")
        sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
