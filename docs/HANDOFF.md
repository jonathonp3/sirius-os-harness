# Multi-PC handoff

This is the public, sanitized handoff template. The exact machine inventory,
usernames, hostnames, and LAN addresses are kept locally outside Git at:

```text
~/.config/sirius-harness/private/HANDOFF.md
```

Do not put the exact inventory back into this repository.

## Topology template

| Role | Host placeholder | Address placeholder | GPU | Model |
| --- | --- | --- | --- | --- |
| Orchestrator | `<orchestrator-host>` | `<orchestrator-lan-ip>` | `<gpu>` | `<model>` |
| Worker A | `<worker-a-host>` | `<worker-a-lan-ip>` | `<gpu>` | `<model>` |
| Worker B | `<worker-b-host>` | `<worker-b-lan-ip>` | `<gpu>` | `<model>` |

The real values are in the private handoff file.

## SSH access

All workers are reachable on the private LAN with SSH key authentication:

```bash
ssh <worker-user>@<worker-lan-ip>
```

## llama service

Every host uses the canonical user unit:

```text
~/.config/systemd/user/llama-server.service
```

Canonical helpers:

```text
~/.local/bin/sirius-harness-llama-start
~/.local/bin/sirius-harness-modelctl
```

Legacy compatibility symlinks:

```text
~/.local/bin/local-harness-llama-start
~/.local/bin/local-harness-modelctl
```

See [llama.cpp and systemd setup](llama-service.md) for host, Distrobox, and
direct-binary variants.

## Model endpoints

```text
<worker-lan-ip>:8080
```

Health and model checks:

```bash
curl -fsS http://<worker-lan-ip>:8080/health
curl -sS http://<worker-lan-ip>:8080/props
curl -sS http://<worker-lan-ip>:8080/v1/models
```

## Worker agent

```text
<worker-lan-ip>:8765
```

Status and capacity:

```bash
curl -sS http://<worker-lan-ip>:8765/v1/capacity
ssh <worker-user>@<worker-lan-ip> \
  'systemctl --user status sirius-worker-agent --no-pager'
```

## Deploying the worker agent

```bash
scp target/release/sirius-worker-agent \
  <worker-user>@<worker-lan-ip>:/tmp/

ssh <worker-user>@<worker-lan-ip> \
  'install -m755 /tmp/sirius-worker-agent ~/.local/bin/sirius-worker-agent'
```

## Service checks

```bash
systemctl --user is-active llama-server.service
systemctl --user is-enabled llama-server.service
systemctl --user status llama-server.service --no-pager
journalctl --user -u llama-server.service -n 80 --no-pager
```

## Model switching

```bash
~/.local/bin/sirius-harness-modelctl list
~/.local/bin/sirius-harness-modelctl select /absolute/path/to/model.gguf
```

`select` writes `~/.config/sirius-harness/selected-model.json`, restarts
`llama-server.service`, waits for `/health`, and rolls back on failure.

## App setup

| App | Role |
| --- | --- |
| Vega GTK | local llama.cpp frontend |
| Lyra Electron | local llama.cpp frontend |
| Altair Native | remote API frontend |
| Deneb Electron | remote API frontend |

Lyra and Vega resolve their model list through
`sirius-harness-modelctl`, which scans the model directory recursively.

## Private inventory policy

Keep these out of Git:

- machine hostnames
- usernames and SSH targets
- LAN IP addresses
- port mappings tied to a specific machine
- private keys, tokens, or secrets

If exact topology needs to be shared, exchange the private file directly or
store it in a separate private repository.
