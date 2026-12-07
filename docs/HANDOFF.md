# Current Multi-PC Setup

Last updated: 2026-12-07  
Repository HEAD when written: provider-manager release (0.3.0)

This is the durable handoff for the local AI / Sirius Harness setup. Read this
first when starting a new chat.

## Latest desktop-app state (2026-12-07)

Current builds:

```text
Altair Native  0.3.0  AppImage + Flatpak
Deneb Electron 0.3.0  AppImage + Flatpak
```

GitHub channels:

- <https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-altair-native>
- <https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest-deneb-electron>

The app release tags contain only the latest 0.3.0 artifacts. The repository's
global "Latest" badge still points at Lyra.

Detailed provider-manager, keychain, discovery, ordering, registry, and
packaging notes: [provider-manager.md](provider-manager.md).

Deneb's Flatpak requires the Electron base before installation:

```bash
flatpak install flathub org.electronjs.Electron2.BaseApp/x86_64/25.08
flatpak install --user ~/Downloads/Deneb-0.3.0.flatpak
```

Altair:

```bash
flatpak install --user ~/Downloads/AltairNative-0.3.0.flatpak
```

## Machines

| Role | Host | Address | GPU | RAM | Model / service |
|---|---|---|---|---|---|
| Host / orchestrator | Wolf-359 | `192.168.50.249` | RX 6600 8 GB | 30 GiB | Qwen3.8-9B-Q4_K_M at `127.0.0.1:8080` |
| Worker PC2 | Taurus | `192.168.50.192` | RX 6600 8 GB | 31 GiB | Qwen3.5-4B-Q4_K_M.gguf at `:8080` |
| Worker PC3 | kylemaster-gaming-2.0 | `192.168.50.80` | RX 9060 XT 16 GB | 30 GiB | Qwen3.5-14B-A3B at `:8080` |
| Worker PC4 | fedora (Lucas) | `192.168.50.103` | RX 6600 8 GB | 30 GiB | Qwen3.5-4B at `:8080` |
| Worker PC5 | Cygnus-Arm (James) | `192.168.50.250` | RX 7600 8 GB | 30 GiB | Qwen3.5-4B at `:8080` |
| Worker PC6 | fedora (Nicholas) | `192.168.50.34` | RX 6600 8 GB | 31 GiB | Qwen3.5-4B at `:8080` |
| Yoga laptop | fedora (Yoga) | `192.168.50.52` | Intel Arc 140T shared | 31 GiB | Qwen3.5-9B at `:8080` |

SSH:

```bash
ssh jonathon@192.168.50.192
ssh kyle@192.168.50.80
ssh lucas@192.168.50.103
ssh james@192.168.50.250
ssh nicholas@192.168.50.34
ssh jonathon@192.168.50.52
```

SSH uses the existing keys; no passwords are stored in this repository.

## What runs where

### Host

- Vega GTK AppImage:
  `/var/home/jonathon/Downloads/VegaGtk-1.0.1-loopguard.AppImage`
- Host model server: `127.0.0.1:8080`
- Worker-pool MCP plugin:
  `/var/home/jonathon/.local/bin/sirius-worker-pool`
- Worker-pool config:
  `~/.config/worker-pool/workers.json`
- Worker job log:
  `~/.local/state/worker-pool/jobs.jsonl`
- MCP config for Vega/Local Harness:
  `~/.harness/mcp.json`
- MCP config for Lyra:
  `~/.config/lyra/mcp.json`

Vega starts the worker-pool MCP server. The server scans for agents and
enforces leases before dispatch.

### PC2

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-4B-Q4_K_M.gguf`
- Model service: `executor-server.service` (user)
- Model endpoint: `http://192.168.50.192:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.192:8765`
- Classes: `bulk`, `draft`
- Slots: 4 normally, 1 in passive-media mode

### PC3 / Kyle

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-14B-A3B-Q4_K_M.gguf`
- Model service: `llama-server.service` (user)
- Model endpoint: `http://192.168.50.80:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.80:8765`
- Classes: `reasoning`, `review`, `draft`
- Slots: 1
- Lyra AppImage:
  `/var/home/kyle/.local/appimages/lyra_electron.appimage`
- Lyra MCP config:
  `/var/home/kyle/.config/lyra/mcp.json`
- Kyle worker-pool config:
  `/var/home/kyle/.config/worker-pool/workers.json`

Kyle’s Lyra has the `worker-pool` MCP entry and a local copy of
`sirius-worker-pool`. His pool contains PC2, his own PC3, PC4, and PC5; it does not
include the Host because the Host 9B server binds `127.0.0.1` only.

### PC4 / Lucas

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-4B-Q4_K_M.gguf`
- Runtime: Distrobox container `llama-build` (Fedora 45)
- llama.cpp build: `~/.local/share/llama.cpp/build`
- Model service: `llama-server.service` (user)
- Model endpoint: `http://192.168.50.103:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.103:8765`
- Classes: `bulk`, `draft`
- Slots: 4 normally, 1 in passive-media mode
- Lyra AppImage:
  `/var/home/lucas/.local/appimages/lyra_electron.appimage`
- PhotoCraft CLI:
  `~/.local/appimages/photocraft-0.23.1/usr/bin/photocraft-cli`
- Lyra MCP config:
  `~/.config/lyra/mcp.json` (`photocraft`, `worker-pool`)
- Lucas worker-pool config:
  `~/.config/worker-pool/workers.json`

PC4 was built on 2026-12-06. It is the same RX 6600 / Ryzen 7 7700 / 30 GiB
class as the Host and PC2.

### PC5 / James

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-4B-Q4_K_M.gguf`
- Runtime: Distrobox container `llama-build` (Fedora 45)
- llama.cpp build: `~/.local/share/llama.cpp/build`
- Model service: `llama-server.service` (user)
- Model endpoint: `http://192.168.50.250:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.250:8765`
- Classes: `bulk`, `draft`
- Slots: 4 normally, 1 in passive-media mode
- GPU: RX 7600 8 GB (Navi 33)
- Lyra AppImage:
  `/var/home/james/.local/appimages/lyra_electron.appimage`
- PhotoCraft CLI:
  `~/.local/appimages/photocraft-0.23.1/usr/bin/photocraft-cli`
- Lyra MCP config:
  `~/.config/lyra/mcp.json` (`photocraft`, `worker-pool`)
- James worker-pool config:
  `~/.config/worker-pool/workers.json`

PC5 was built on 2026-12-06. It uses the same 4B model as PC2/PC4.

### PC6 / Nicholas

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-4B-Q4_K_M.gguf`
- Runtime: Distrobox container `llama-build` (Fedora 45)
- llama.cpp build: `~/.local/share/llama.cpp/build`
- Model service: `llama-server.service` (user)
- Model endpoint: `http://192.168.50.34:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.34:8765`
- Classes: `bulk`, `draft`
- Slots: 4 normally, 1 in passive-media mode
- GPU: RX 6600 8 GB (Navi 23)
- Lyra AppImage:
  `~/.local/appimages/lyra_electron.appimage`
- PhotoCraft CLI:
  `~/.local/appimages/photocraft-0.23.1/usr/bin/photocraft-cli`
- Lyra MCP config:
  `~/.config/lyra/mcp.json` (`photocraft`, `worker-pool`)

PC6 was built on 2026-12-06. The Vulkan build initially hit a parallel shader
generation failure; rerunning `cmake --build ... -j4` completed successfully.
Use `-j4` for reproducible builds on this class of machine.

### Yoga laptop

- Model: `~/.local/share/llama.cpp/models/Qwen3.5-9B-Q4_K_M.gguf`
- Runtime: Distrobox container `llama-build` (Fedora 45)
- GPU: Intel Arc 140T via Mesa Vulkan, shared system memory
- Model service: `llama-server.service` (user)
- Model endpoint: `http://192.168.50.52:8080`
- Capability/lease agent:
  `~/.local/bin/sirius-worker-agent`
- Agent config:
  `~/.config/sirius-worker-agent/config.json`
- Agent service:
  `sirius-worker-agent.service` (user)
- Agent endpoint: `http://192.168.50.52:8765`
- Classes: `review`, `draft`
- Slots: 1
- Vega MCP:
  `~/.harness/mcp.json` (`photocraft`, `worker-pool`)
- Yoga worker-pool config:
  `~/.config/worker-pool/workers.json`

The Yoga uses the Intel iGPU through Distrobox Vulkan. Its worker capacity does
not report a dedicated VRAM device because the Arc uses shared system memory;
the CPU/user guard and one-slot limit still apply. The agent does not currently
check battery/AC state, so stop the worker agent if the laptop must stay off the
pool while portable.

## Worker-agent architecture

Source:

```text
crates/worker-agent/
```

Deploy files:

```text
deploy/worker-agent/config.example.json
deploy/worker-agent/sirius-worker-agent.service
```

Ports:

```text
8765  agent HTTP API
8766  UDP announcements
8764  UDP discovery query responses
```

API:

```text
GET  /health
GET  /v1/capacity
GET  /v1/leases
POST /v1/lease
POST /v1/lease/{id}/renew
POST /v1/lease/{id}/release
```

The agent records:

- CPU load and available RAM
- GPU utilization and VRAM through `/sys/class/drm`
- graphical session idle state through `loginctl`
- game / Proton / Wine process names
- passive browser/media playback through `pactl`
- active leases and available slots

The Host must hold a lease before sending a model request. A healthy model
endpoint alone is not permission to use the PC.

## Resource policy

### Blocked

- A game or Proton/Wine process is running.
- The local user is active and not in passive-media mode.
- CPU or GPU is above the configured limits.
- No slot or insufficient free VRAM.
- The lease has expired.

### Passive media

Watching YouTube/video is allowed when:

```text
browser/player audio is active
no game process
user idle >= media_idle_seconds (default 10s)
CPU below media_max_cpu_percent (default 60%)
GPU below media_max_gpu_percent (default 60%)
```

Then the agent advertises **one slot**, not its normal slot count.

Muted video is not detected; it falls back to the active-user rule.
Active typing/clicking also falls back to the active-user rule.

### Game preemption

With `stop_on_game: true`:

```text
game starts while a remote lease is active
→ leases cleared
→ model_service stopped
→ service restarted after game exits and user is idle
```

This is implemented for games. A merely active desktop user blocks new leases
but does not stop an in-flight non-game request; that request ends at its token
limit or lease expiry.

## Host worker pool

The plugin supports:

```text
workers_list
dispatch
dispatch_many
dispatch_pair
```

Routing:

| Class | Worker |
|---|---|
| `bulk`, `draft` | PC2/PC4/PC5/PC6 4B, least-loaded |
| `reasoning` | PC3 14B |
| `review` | PC3 14B or Yoga 9B |
| `planning`, `verify` | Host 9B |

Every result is labeled:

```json
{"verified": false, "gate": "unverified"}
```

Class token defaults:

```text
bulk 256, draft 512, planning 1024, verify 1024, reasoning 2048, review 2048
```

Results include `max_tokens`, `finish_reason`, and `truncated`. The job log is
keyed by stable worker ID.

CLI:

```bash
~/.local/bin/sirius-worker-pool workers
~/.local/bin/sirius-worker-pool dispatch --class bulk --prompt '...'
~/.local/bin/sirius-worker-pool dispatch --class reasoning --max-tokens 2048 --prompt '...'
```

The Host configuration can use static `agent_endpoint` values as a fallback;
startup discovery also broadcasts and probes known hosts.

## Accuracy evidence so far

Small 8-task executable code suite:

| Worker | Score | Notes |
|---|---:|---|
| Host 9B | 8/8 | most reliable in this sample |
| PC2 4B | 7/8 | real `word_freq` logic bug |
| PC3 14B | 8/8 when given 2048 tokens | was truncated at 1500/600 earlier |

Do not treat this as proof of routing policy. The next required test is a
stratified 20-task blind rubric with functional and diagnostic scores separated.
The current default remains:

```text
PC2/PC3 → drafts
Host 9B → planning, assessment, verification
all worker output → unverified until gated
```

## PhotoCraft context

The first generated image is:

```text
/var/home/jonathon/Documents/photocraft-test/wolf-sunset.png
/var/home/jonathon/Documents/photocraft-test/wolf-sunset.spec.json
```

`run_spec` completed 13 shapes with 0 failures. Visual critique passed.
`document_check` returned `valid: false, score: 60, "no shape layers",
canvas 0x0` because it inspected an empty document, not the exported
composition. The deterministic gate is therefore **not evaluated**, not an
image failure.

PhotoCraft docs: [photocraft.md](photocraft.md).

## Automatic skills and plugins updates

Vega 1.0.10 checks this manifest on startup:

```text
https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/updates.json
```

If the manifest version differs from
`~/.config/sirius-harness/update-state.json`, Vega downloads the repository
archive, updates skills and plugin packages, then shows:

```text
Plugins and skills updated
```

The dialog lists the updated names. Bump `updates.json` whenever skills,
plugins, or their packaged commands change. See [updates.md](updates.md).

Lyra Electron 0.1.9 runs `backend/altair --update` before starting the backend
and shows the same native `Plugins and skills updated` dialog.

## Live Flatpak MCP verification

On 2026-12-06, the Lyra Flatpak (0.1.8) successfully made a live PhotoCraft
MCP call through `flatpak-spawn --host`:

```text
tool:   mcp__photocraft__run_spec
path:   /var/home/jonathon/Documents/flatpak-build/flatpak-mcp-simple.spec.json
result: design_check.valid = true, score = 100
output: /var/home/jonathon/Documents/flatpak-build/flatpak-mcp-test.png
```

The prompt used a fixed spec file and a single `run_spec` call, avoiding fragile
inline shape arguments. This closes the Flatpak MCP bridge test.

## Known issues / next steps

1. **Agent API is unauthenticated by default.** Add `token` to each agent
   config and `api_key` to the matching host worker.
2. **In-flight non-game work is not preempted.** Only games currently trigger a
   model-service stop.
3. **PC3 discovery was initially missed** by broadcast. Static `agent_endpoint`
   values and unicast probes are the fallback. Keep them.
4. **Host 9B is local-only** (`127.0.0.1:8080`). Kyle’s Lyra cannot use it
   remotely. Either expose the Host server on LAN with a token or leave it as the
   planner/verifier.
5. **8 GB workers need capability routing.** Do not treat four 8 GB PCs as one
   32 GB pool. Give them `bulk`/`draft` classes and 4B/7B models.
6. **PhotoCraft deterministic check** needs to be bound to the document produced
   by `run_spec`.
7. **20-task accuracy rubric** is still pending.
8. **PC4 was unreachable during PC5 setup.** Its config remains valid; check
   power/network and the `sirius-worker-agent` service when it returns.
9. **PC4 and PC5 were offline during PC6 setup.** Their pool entries remain;
   recheck power/network before relying on them.
10. **PC6 was active during setup.** Its pool capacity stays denied until the
    user is idle or the passive-media thresholds are met.

## Health checks

```bash
# Host pool
~/.local/bin/sirius-worker-pool workers

# PC2
curl -s http://192.168.50.192:8765/v1/capacity
curl -s http://192.168.50.192:8080/health

# PC3
curl -s http://192.168.50.80:8765/v1/capacity
curl -s http://192.168.50.80:8080/health

# PC4
curl -s http://192.168.50.103:8765/v1/capacity
curl -s http://192.168.50.103:8080/health

# PC5
curl -s http://192.168.50.250:8765/v1/capacity
curl -s http://192.168.50.250:8080/health

# PC6
curl -s http://192.168.50.34:8765/v1/capacity
curl -s http://192.168.50.34:8080/health

# Yoga
curl -s http://192.168.50.52:8765/v1/capacity
curl -s http://192.168.50.52:8080/health

# Agent services
ssh jonathon@192.168.50.192 'systemctl --user status sirius-worker-agent --no-pager'
ssh kyle@192.168.50.80 'systemctl --user status sirius-worker-agent --no-pager'
ssh lucas@192.168.50.103 'systemctl --user status sirius-worker-agent --no-pager'
ssh james@192.168.50.250 'systemctl --user status sirius-worker-agent --no-pager'
ssh nicholas@192.168.50.34 'systemctl --user status sirius-worker-agent --no-pager'
ssh jonathon@192.168.50.52 'systemctl --user status sirius-worker-agent --no-pager'
```

## Updating the agent

```bash
cd /var/home/jonathon/sirius-os-harness
cargo build --release -p worker-agent

# PC2
scp target/release/sirius-worker-agent jonathon@192.168.50.192:/tmp/
ssh jonathon@192.168.50.192 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'

# PC3
scp target/release/sirius-worker-agent kyle@192.168.50.80:/tmp/
ssh kyle@192.168.50.80 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'

# PC4
scp target/release/sirius-worker-agent lucas@192.168.50.103:/tmp/
ssh lucas@192.168.50.103 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'

# PC5
scp target/release/sirius-worker-agent james@192.168.50.250:/tmp/
ssh james@192.168.50.250 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'

# PC6
scp target/release/sirius-worker-agent nicholas@192.168.50.34:/tmp/
ssh nicholas@192.168.50.34 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'

# Yoga
scp target/release/sirius-worker-agent jonathon@192.168.50.52:/tmp/
ssh jonathon@192.168.50.52 \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent && systemctl --user restart sirius-worker-agent'
```

## Resume checklist

1. Read this file and [worker-agent.md](worker-agent.md).
2. Run `~/.local/bin/sirius-worker-pool workers`.
3. Confirm PC2/PC4/PC5/PC6 accept when idle; PC3 denies when Kyle is active.
4. Open Vega from the desktop with the Host endpoint for planning + worker pool.
5. For a worker-only test, open Vega with `HARNESS_ENDPOINT` pointing to PC2, PC3, PC4, PC5, or PC6.
6. Keep all worker output `gate: unverified` until the Host verifies it.

## Related docs

- [Worker agent](worker-agent.md)
- [Worker pool](worker-pool.md)
- [Verification and routing](verification-routing.md)
- [PhotoCraft](photocraft.md)
