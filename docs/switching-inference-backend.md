# Switching a machine between inference backends

Some machines run more than one inference stack against the same GPU — for
example a vendor engine on one port and `llama-server` on another. Only one
backend should own the GPU at a time.

This procedure is deliberately inventory-neutral. Substitute the local
host, user, service, port, model and agent values for the machine you are
changing.

## Record the current state

Before changing anything:

```bash
# Active backend services
systemctl --user list-units --type=service --all | grep -E 'llama|strata|inference'

# Which process owns the port
ss -ltnp | grep ':<port>'

# Current model and per-slot context
curl -fsS http://127.0.0.1:<port>/props

# Worker agent target
cat ~/.config/sirius-worker-agent/config.json

# Scheduler/pool entry, if it is static
cat ~/.config/worker-pool/workers.json
```

Record:

```text
current service:
current port:
current model:
current context / slots:
worker model:
worker endpoint:
worker slots:
pool entry:
```

Back up the files you will edit:

```bash
STAMP=$(date +%Y%m%d-%H%M%S)
BK="$HOME/.config/sirius-harness/backups/backend-switch-$STAMP"
mkdir -p "$BK"
cp -a ~/.config/sirius-worker-agent/config.json "$BK/" 2>/dev/null || true
cp -a ~/.config/worker-pool/workers.json "$BK/" 2>/dev/null || true
```

## Prepare the target backend

Confirm the target model file exists and its context/slot settings before
stopping the working backend.

```bash
python3 - <<'PY'
import json, os
p = os.path.expanduser("~/.config/sirius-harness/selected-model.json")
d = json.load(open(p))
print({k: d.get(k) for k in ("name", "path", "ctx_size", "parallel",
                            "n_cpu_moe", "threads", "flash_attn")})
print("model exists:", os.path.isfile(d.get("path", "")))
PY
```

For `llama-server`, the normal source of truth is `selected-model.json`;
systemd environment drop-ins are fallbacks. Keep only one drop-in for a
given setting so later edits are predictable.

## Stop the active backend

Stop the current stack first so both do not compete for VRAM:

```bash
systemctl --user stop <current-service>
```

Use `disable --now` instead of `stop` only when the old backend should not
return at boot.

Start the target backend:

```bash
# Temporary switch
systemctl --user start <target-service>

# Permanent switch
systemctl --user enable --now <target-service>
```

If the machine boots the old backend intentionally, leave the new service
disabled at boot and start it manually only while in use.

## Update the worker agent

A worker agent is only useful if its model endpoint matches the running
backend. Update the model, endpoint and slot count together:

```bash
python3 - <<'PY'
import json, os
p = os.path.expanduser("~/.config/sirius-worker-agent/config.json")
d = json.load(open(p))
d.update({
    "model": "<target-model-id>",
    "model_endpoint": "http://<host>:<target-port>",
    "slots": <target-slots>,
})
json.dump(d, open(p, "w"), indent=2)
open(p, "a").write("\n")
PY
systemctl --user restart sirius-worker-agent.service
```

If the scheduler keeps its own static worker list, update its entry too:

```json
{
  "id": "<worker-id>",
  "endpoint": "http://<host>:<target-port>",
  "model": "<target-model-id>",
  "slots": 1
}
```

Do not leave the agent pointing at the old port; it will accept work and
route it to a backend that is no longer running.

## Verify

Check the backend first:

```bash
curl -fsS http://<host>:<target-port>/health
curl -fsS http://<host>:<target-port>/props
```

Expected:

```text
health      = 200
n_ctx       = <per-slot context>
total_slots = <target-slots>
model       = <target-model-id>
```

Then check the agent:

```bash
curl -fsS http://<host>:8765/v1/capacity
```

Expected:

```text
worker_id   = <worker-id>
model       = <target-model-id>
slots       = <target-slots>
accepting   = true
```

Finally confirm the pool reports the same model and endpoint.

## Roll back

Rollback is the same procedure in reverse:

```bash
systemctl --user disable --now <target-service>
systemctl --user start <current-service>
```

Restore the worker agent model, endpoint and slots from the backup or edit
them to the old values, restart the agent, and restore the pool entry.

## Notes

- Never run two GPU inference backends at once; startup may appear to work
  while both fight for VRAM.
- Keep API keys and LAN-bound inference endpoints off public interfaces.
- `selected-model.json` overrides environment fallbacks in the llama.cpp
  launcher. Change the model file, not just the drop-in, when switching models.
- Record the effective context per slot, not only the total context. The
  scheduler and prompt budget use the per-slot value.
- Use a new backup directory for each switch so rollback is unambiguous.
