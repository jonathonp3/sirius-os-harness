# Worker Agent

The worker agent runs on each shared PC. It is the part that knows whether the
machine is actually safe to use for remote inference.

```text
HTTP API:       0.0.0.0:8765
Broadcast:      UDP 8766
Query responses: UDP 8764
```

The Host scans for agents when Vega or Lyra starts. A worker is used only after
the Host obtains a lease.

## Why a lease

A healthy llama-server endpoint does not mean the PC is free. The agent checks:

```text
local graphical session idle state
game / Steam / Proton / Wine processes
CPU load
GPU utilization
free VRAM
active leases
```

If the user is actively working, or a game is running, the agent refuses new
leases. Passive video playback is the exception, with a reduced slot count.
This is admission control, not GPU partitioning.

## Passive media mode

Watching YouTube or another video is not treated the same as gaming or active
work. The agent allows a reduced pool only when all of these are true:

```text
a configured media application has an active audio stream
no game/Proton/Wine process is running
the user has been idle for media_idle_seconds (default 10s)
CPU is below media_max_cpu_percent (default 60%)
GPU is below media_max_gpu_percent (default 60%)
```

In passive media mode the worker advertises **one slot**, not its full slot
count, so a 4B bulk job can share an 8 GB GPU with video decode without four
parallel requests.

Muted video is not detected through the audio stream; it falls back to the
normal active-user rule. A video that is playing while the user is actively
typing also falls back to the active-user rule.

## API

```text
GET  /health
GET  /v1/capacity
GET  /v1/leases
POST /v1/lease
POST /v1/lease/{id}/renew
POST /v1/lease/{id}/release
```

A capacity response includes:

```json
{
  "worker_id": "pc2-4b",
  "accepting": true,
  "hard_busy": false,
  "resource_busy": false,
  "resources": {
    "cpu_percent": 1.7,
    "ram_available_mb": 20044,
    "vram_total_mb": 8176,
  "vram_used_mb": 196,
  "gpu_busy_percent": 0,
  "user_idle_seconds": 29983,
  "user_active": false,
  "game_processes": [],
  "media_playing": false,
  "media_apps": []
}
}
```

## Install

Build:

```bash
cargo build --release -p worker-agent
```

Install the binary, config, and user service:

```bash
install -Dm755 target/release/sirius-worker-agent ~/.local/bin/sirius-worker-agent
install -Dm644 deploy/worker-agent/config.example.json ~/.config/sirius-worker-agent/config.json
install -Dm644 deploy/worker-agent/sirius-worker-agent.service ~/.config/systemd/user/sirius-worker-agent.service
systemctl --user daemon-reload
systemctl --user enable --now sirius-worker-agent
```

Adjust `worker_id`, `classes`, `model`, `model_endpoint`, `slots`, and
`model_service` for each PC.

## Resource precedence

The agent refuses leases when:

- the local graphical session is active;
- a configured game process is running;
- CPU or GPU utilization is above the configured ceiling;
- the worker is already at its slot limit;
- the requested VRAM is not free.

With `stop_on_game: true`, if a game starts while a remote lease is active, the
agent clears the leases and stops `model_service`. It restarts the service after
the game exits and the user becomes idle. Local use therefore wins.

## Multiple 8 GB PCs

Each worker advertises its own classes, model, slots, and VRAM. The Host routes
by capability:

```text
4B/7B workers → bulk drafts
16 GB worker  → 14B reasoning drafts
Host 9B       → planning and verification
```

Do not treat four 8 GB PCs as one 32 GB pool.

## Host configuration

Add the agent address to each worker:

```json
{
  "id": "pc2-4b",
  "endpoint": "http://<worker-lan-ip>:8080",
  "agent_endpoint": "http://<worker-lan-ip>:8765",
  "classes": ["bulk", "draft"],
  "slots": 4
}
```

Discovery config:

```json
{
  "discovery": {"enabled": true, "port": 8766, "query_port": 8764}
}
```

The Host plugin scans at startup and applies a six-second discovery window for
CLI/SMOKE calls. Vega and Lyra keep the MCP server alive, so announcements
continue to refresh.

## Security

The HTTP API is unauthenticated by default. Set `token` in the worker config and
`agent_token` on the matching host worker to require:

```text
Authorization: Bearer <token>
```

The model server remains a separate endpoint; secure it separately.
