# llama.cpp and systemd setup

This is the exact local-model service setup used by the Sirius Harness apps.
It covers the host and the PC2 fallback worker. The service is a **user**
systemd unit, not a system unit.

## Topology

```text
Vega / Lyra
        |
        | OpenAI-compatible HTTP
        v
127.0.0.1:8080 (host)  or  0.0.0.0:8080 (PC2)
        ^
        |
llama-server in a Distrobox container
        ^
        |
llama-server.service (systemd --user)
        ^
        |
sirius-harness-llama-start
```

Vega and Lyra never start `llama-server` directly. They select a model with
`sirius-harness-modelctl`, which writes `selected-model.json` and restarts the
user service.

## Files

| Purpose | Host | Distrobox worker | Native worker |
| --- | --- | --- | --- |
| User unit | `~/.config/systemd/user/llama-server.service` | same | same |
| Start script | `~/.local/bin/sirius-harness-llama-start` | same | same |
| Model control | `~/.local/bin/sirius-harness-modelctl` | same | same |
| Health check | `~/.local/bin/sirius-harness-health` | same | same |
| Selected model | `~/.config/sirius-harness/selected-model.json` | same | same |
| Models | `~/.local/share/llama.cpp/models/` | same | same |
| Runtime | Distrobox `llama-dev` | Distrobox `llama-build` | native binary |
| llama-server binary | `~/.local/share/llama.cpp/build/bin/llama-server` | `~/llama.cpp-distrobox/build/bin/llama-server` | `~/.local/share/llama.cpp/bin/llama-server-qwen4` |
| Bind address | `127.0.0.1` | `0.0.0.0` | `0.0.0.0` |

Every helper, unit, and config path uses the `sirius-harness-*` name. The old
`local-harness-*` symlinks and the `~/.config/local-harness` tree are gone; the
apps no longer read or write them.

## Unit

`~/.config/systemd/user/llama-server.service`:

```ini
[Unit]
Description=llama.cpp server in Distrobox
After=default.target

[Service]
Type=simple
ExecStart=%h/.local/bin/sirius-harness-llama-start
ExecStop=/usr/bin/podman stop --time 10 --ignore llama-dev
Restart=on-failure
RestartSec=5
TimeoutStopSec=60
LimitNOFILE=1048576

[Install]
WantedBy=default.target
```

On PC2, only `ExecStop` differs:

```ini
ExecStop=/usr/bin/podman stop --time 10 --ignore llama-build
```

Install and enable:

```bash
systemctl --user daemon-reload
systemctl --user enable --now llama-server.service
systemctl --user status llama-server.service
```

## Start script

`~/.local/bin/sirius-harness-llama-start` reads:

```text
~/.config/sirius-harness/selected-model.json
```

and starts the model through Distrobox. The host command shape is:

```bash
/usr/bin/distrobox enter --name llama-dev --no-tty -- \
  /usr/bin/env LD_LIBRARY_PATH="$HOME/.local/share/llama.cpp/build/bin" \
  "$HOME/.local/share/llama.cpp/build/bin/llama-server" \
    --model "$MODEL" \
    --alias "$ALIAS" \
    --n-gpu-layers "$GPU_LAYERS" \
    [--n-cpu-moe "$N_CPU_MOE"] \
    --host 127.0.0.1 \
    --port 8080 \
    --ctx-size "$CTX_SIZE" \
    --device Vulkan0 \
    --flash-attn on \
    --jinja \
    --threads 8 \
    --predict 4096 \
    --parallel 1 \
    --cors-origins localhost
```

PC2 uses `--name llama-build`, the PC2 binary path, `--host 0.0.0.0`, and does
not pass `--device Vulkan0`.

If `gpu_layers` is absent from `selected-model.json`, the host script chooses:

```text
30B model   -> 24
9B/7B/2B    -> 99
other       -> 24
```

It loads `mmproj` when a valid `mmproj` path is present.

## Selected model

The model-control helper writes:

```text
~/.config/sirius-harness/selected-model.json
```

Example for PC2:

```json
{
  "path": "/var/home/jonathon/.local/share/llama.cpp/models/Qwen3.8-9B-Q4_K_M.gguf",
  "alias": "Qwen3.8-9B-Q4_K_M",
  "name": "Qwen3.8-9B-Q4_K_M",
  "gpu_layers": 99,
  "ctx_size": 16384
}
```

Example host high-memory model:

```json
{
  "path": "/var/home/jonathon/.local/share/llama.cpp/models/qwen3.6-35b-a3b/Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf",
  "alias": "Qwen3.6-35B-A3B-UD-Q4_K_XL",
  "name": "Qwen3.6-35B-A3B-UD-Q4_K_XL",
  "gpu_layers": 99,
  "ctx_size": 32768,
  "n_cpu_moe": 20
}
```

Keys other than `path`, `alias` and `name` are carried through untouched by
`select`, so tuning a model to the card does not have to be redone. The
optional keys the start script understands are:

| key | meaning |
| --- | --- |
| `gpu_layers` | `--n-gpu-layers`; inferred from the model name when absent |
| `ctx_size` | `--ctx-size`; falls back to `HARNESS_LLAMA_CTX`, then 16384 |
| `n_cpu_moe` | `--n-cpu-moe`, for offloading experts when VRAM is short |
| `threads` | `--threads`; defaults to 8 |
| `flash_attn` | `--flash-attn` (`on` or `off`); defaults to `on` |
| `mmproj` | `--mmproj`, the vision projector |
| `ple` | `--ple`, an extra shard such as an n-gram table |

Copy the same file to `~/.config/sirius-harness/selected-model.json` if the
GTK apps need the current selector alongside the service selector.

## Automatic tuning

`sirius-harness-modelctl tune` benchmarks candidate launch settings and writes
the winner back to `selected-model.json`. It restarts `llama-server` for each
candidate, measures a warm completion with `bench_once`, and records every run
in `~/.local/share/sirius-harness/llama-tune.jsonl`.

```bash
# Default: all-GPU plus n_cpu_moe 26/30/34, 6/8/10/12 threads, flash on/off
sirius-harness-modelctl tune

# Narrow or extend the candidate lists; 'all' means all experts on GPU
sirius-harness-modelctl tune --moe-values all,26,30,34 --thread-values 6,8,10,12

# Inspect without restarting anything
sirius-harness-modelctl tune --dry-run
```

It backs up the selected model first, restores the last good settings if a
candidate will not become healthy, stops after two stages without a >2% decode
gain, and leaves the winning `n_cpu_moe`, `threads` and `flash_attn` in place.
The `n_cpu_moe` stage always includes **all experts on GPU** (no key / `all`)
as well as CPU-offload values. On a 16 GB host with a 24k slot, all-GPU can be
substantially faster; the tuner now tests that baseline instead of assuming an
offload is required. Other models still get the threads and flash stages.

## Models split across files

Some models ship as more than one file. `modelctl` handles them, but the naming
rule matters because llama.cpp finds the extra shards by filename.

### Shards of one model

A model split by size is named `NAME-00001-of-000NN.gguf` and llama.cpp loads
the rest because they sit beside shard 1 with that name. Give `install` the
first shard and it fetches every shard:

```bash
~/.local/bin/sirius-harness-modelctl install owner/repo NAME-00001-of-00002.gguf
```

Only shard 1 is offered in `list`: the others carry the same model and cannot
load on their own, so `select` refuses them and tells you the first shard to
use instead.

### Extra shards that are not named as shards

Some repositories keep an extra table under its own name - Qwen4's n-gram table
lives at `ngram/...-ngram-Q8_0.gguf`, not at `NAME-00002-of-00002.gguf`. Such a
file has no architecture of its own, so llama.cpp only loads it when it is
passed explicitly with `--ple`. Name it at install time:

```bash
~/.local/bin/sirius-harness-modelctl install ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF \
  Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf \
  --ple ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf
```

`install` writes the path to a `NAME-00001-of-00002.gguf.ple` sidecar beside the
model. `select` copies it into `selected-model.json` as `ple`, and the start
script passes `--ple <path>`. No symlink is needed: the table may live in any
directory, on any drive.

The same sidecar mechanism carries the vision projector, written as `.mmproj`
and passed as `--mmproj`.

A split model needs both files to load. If only shard 1 is present the start
script exits with the path it expected, so check `ls` before blaming the card.

## Giving the model sight

A vision-capable model needs a projector beside it, passed as `--mmproj`. For
Qwen4 the projector covers every quant build, so it is one file regardless of
which build is installed:

```bash
~/.local/bin/sirius-harness-modelctl install \
  ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF \
  Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf \
  --ple ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf \
  --mmproj mmproj-Qwen4-35B-A3B-BF16.gguf
```

`select` copies the projector into `selected-model.json` as `mmproj`, and
`list` reports the model as `"vision": true`.

### Keeping the projector off the card

With the weights already filling the card there is no room left for the 861 MiB
projector, and llama.cpp fails the load rather than degrading. The start script
therefore checks free VRAM and passes `--no-mmproj-offload` when it is tight,
which runs the encoder on the CPU: a few seconds on image turns, and the prompt
budget is untouched, because unlike lowering `ctx_size` it costs no context.

Override the decision when you know better:

```json
{
  "mmproj": "/path/to/mmproj.gguf",
  "mmproj_offload": false
}
```

`mmproj_offload: false` forces the CPU; `true` forces the card and will fail the
load if it does not fit. `HARNESS_LLAMA_MMPROJ_OFFLOAD=0|1` does the same from
the environment, and `mmproj_vram_mb` changes the free-memory threshold the
automatic choice uses (default 1200).

## Session memory profiles

Vega and Lyra normally run the model with the selected-model settings as their
default profile. When a local agent run reaches the point where it would prune
tool results or compact earlier history (80% of the prompt budget), it first
asks the app for a larger window. The app writes a temporary profile overlay,
restarts `llama-server`, waits for health, and returns the new window to the
same run. Compaction is skipped when the expansion succeeds. The chat is not
reset and the user message is not duplicated.

The profile file is:

```text
~/.config/sirius-harness/session-profile.json
```

It is read by `sirius-harness-llama-start` and overlays the selected-model
configuration only while its owning Vega or Lyra backend process is alive:

```json
{
  "pid": 1234,
  "session": "1a2b...-3",
  "ctx_size": 49152,
  "kv_offload": false,
  "mmproj_offload": false
}
```

The long profile uses 49,152 tokens of context with the KV cache in system RAM
and the vision projector on CPU. `kv_offload: false` emits
`--no-kv-offload`; `mmproj_offload: false` emits `--no-mmproj-offload`.
This is a memory/performance tradeoff, not a free context extension: in testing
the Qwen4-35B CPU-KV profile decoded around 14.6 tokens/s versus roughly 70
tokens/s with the 32k GPU profile.

Vega and Lyra hold the long profile for the active chat. They remove the overlay
and restore the default profile when the active chat changes, when the model is
switched, or when the app closes. In Lyra, the shared harness server owns the
profile and resets it on chat/model/provider changes, backend restart, or app
exit; the UI also syncs the displayed chat on a switch, and the server clears a
stale chat profile before a different chat runs. The start helper ignores an
overlay whose PID is no longer alive. An explicit `HARNESS_CONTEXT_LIMIT` below
49,152 prevents promotion.

The feature requires an updated `sirius-harness-llama-start` and
`sirius-harness-modelctl` from the same release. Existing installations should
rerun `setup-assets.sh` after updating the AppImage; otherwise the app may
report that a memory-profile switch failed.

There is no native partial-KV or SSD tier for active generation in this
llama.cpp build. `--no-kv-offload` moves the entire KV cache to RAM; SSD use is
limited to the operating system's uncontrolled swap or cold session caches.

## Visual critique

`sirius-vision-critique IMAGE` asks a vision model to critique an export. It
works on PNG, JPEG, WebP, and renders a PSD/PSB preview first.

The model is resolved rather than hardcoded: `--model`/`--mmproj`, then
`vision_model`/`vision_mmproj` in `selected-model.json`, then
`SIRIUS_VISION_MODEL`/`SIRIUS_VISION_MMPROJ`, then the projector of whichever
model is selected, then the built-in Qwen3VL-8B default. The fourth step means a
machine with a vision-capable model needs no second model for critique.

It runs with `-ngl 0 --no-mmproj-offload`: entirely on the CPU, so it works
while the model service holds the card.

## Switching models

Use the same helper on every PC:

```bash
~/.local/bin/sirius-harness-modelctl list
~/.local/bin/sirius-harness-modelctl select /absolute/path/to/model.gguf
~/.local/bin/sirius-harness-modelctl details /absolute/path/to/model.gguf
```

`select` updates `selected-model.json`, restarts `llama-server.service`, waits
for `/health`, and rolls back on failure. If invoking a restart manually:

`details` reports every shard (including missing ones), the vision projector,
the extra PLE shard, and the selected tuning. Vega and Lyra expose the same
inventory from **Models → Details**.

```bash
systemctl --user restart llama-server.service
```

Never start a second llama-server on port 8080 while the unit is active.

## Verification

```bash
systemctl --user is-active llama-server.service
systemctl --user is-enabled llama-server.service
curl -fsS http://127.0.0.1:8080/health
curl -sS http://127.0.0.1:8080/props
curl -sS http://127.0.0.1:8080/v1/models
```

Expected:

```text
active
enabled
{"status":"ok"}
model_alias and model_path present
the same model id in /v1/models
```

## In-app setup validation

Vega and Lyra expose **Settings → Local runtime → Setup check**. It runs
`sirius-harness-modelctl doctor`, which checks:

- installed model/launch/health helpers
- the systemd user unit and `llama-server` binary
- Distrobox, or direct-binary mode
- the selected model, projector, and extra shard
- the model directory
- service state, the `/health` endpoint, active model, and app leases

The same checks are available from a shell:

```bash
~/.local/bin/sirius-harness-modelctl doctor
```

On PC2, the worker endpoint is `http://<worker-lan-ip>:8080`, so the bind must
be `0.0.0.0`, not `127.0.0.1`.

## On-demand lifecycle

The apps own the service lifetime. Vega and Lyra each take a lease
at startup and release it on quit:

```bash
sirius-harness-modelctl acquire --pid <app-pid>   # starts the service if needed
sirius-harness-modelctl release --pid <app-pid>   # stops it when no lease remains
```

Leases live in `~/.local/share/sirius-harness/llama-leases/`; a lease whose
process is gone is pruned on the next acquire or release. Two apps open means
two leases, and the model stays loaded until both close.

Both apps show the selected model, service health, context size, quantization,
slots, vision projector, and last tune result in **Settings → Local runtime**.
The Start and Stop buttons are manual overrides; they do not add or remove the
app's own lease. Start or stop the model service while no chat is running.

Because of this the unit is installed **disabled**: it starts with the first
app and stops with the last. Installers run `systemctl --user disable
llama-server.service` rather than `enable`. For a machine that should serve the
model permanently (a worker host, for example), override that:

```bash
systemctl --user enable --now llama-server
```

`modelctl start` and `modelctl stop` remain available for scripts, and
`modelctl leases` prints the current holders.

### Starting it without a front end

The apps start the service for their own use. To use the model from a worker
pool, a script, or a CLI without opening a front end, start it yourself:

```bash
~/.local/bin/sirius-harness-modelctl start   # prints the model once healthy
~/.local/bin/sirius-harness-modelctl stop    # frees the card again
```

`systemctl --user start llama-server` is equivalent; `start` just waits for
health (up to 240 s) and reports the model. A cold load takes about 7 s on the
16 GB card — that is weights and projector upload, not a hang.

A manually started server holds no lease, so the next app that opens **and
closes** stops it: its release finds no leases left. If the model must stay up
while a front end is also used, hold a lease for as long as you need it:

```bash
~/.local/bin/sirius-harness-modelctl acquire --pid $$   # this shell's PID
~/.local/bin/sirius-harness-modelctl release --pid $$   # give it back
```

The lease disappears when that shell exits, so release it or keep the shell
open for the duration of the pool job.

For a host whose whole job is serving the model (a worker PC), make it start at
boot instead of relying on leases:

```bash
systemctl --user enable --now llama-server
```

Check what is running and who holds it:

```bash
~/.local/bin/sirius-harness-modelctl status
~/.local/bin/sirius-harness-modelctl leases
```

## Health check

`sirius-harness-health` is a read-only snapshot of the host and the model
service. Both Vega and Lyra use the same helper.

Install it either way:

```bash
# From a source checkout, alongside the other helpers
install -m755 apps/vega/assets/helpers/sirius-harness-health ~/.local/bin/sirius-harness-health

# Or run the app's installer, which installs every helper at once
apps/vega/packaging/setup-assets.sh
```

An installed app carries the same script: Vega at
`/usr/share/vega/setup-assets.sh`, Lyra at `resources/setup-assets.sh`
inside the AppImage. Either installs every helper, so running one is enough —
see [Installation](install.md).

Run it:

```bash
~/.local/bin/sirius-harness-health          # service, /health, /props, host state
~/.local/bin/sirius-harness-health --bench  # prefill and decode throughput
```

The status run needs `curl` and `systemctl --user`; the podman, distrobox and
`rpm-ostree` sections degrade quietly where those tools are absent. It does
**not** refresh package metadata, so it is safe to run while a chat is open.
`--bench` needs `sirius-harness-modelctl` and a healthy `llama-server`, and
because it occupies the model's only slot, run it when nothing is streaming.
See [Tunables and rebuilds](tunables.md#measure-before-and-after-tuning) for
the fields it reports and where results are recorded.

## PC2 standardization procedure

This is the exact procedure used to replace the transient
`qwen38-fallback.service`:

```bash
# On PC2
install -m755 sirius-harness-llama-start ~/.local/bin/sirius-harness-llama-start
install -m755 sirius-harness-modelctl ~/.local/bin/sirius-harness-modelctl
install -m755 sirius-harness-health ~/.local/bin/sirius-harness-health
install -m644 llama-server.service ~/.config/systemd/user/llama-server.service
cp selected-model.json ~/.config/sirius-harness/selected-model.json
systemctl --user daemon-reload
systemctl --user disable --now qwen38-fallback.service
podman stop --time 10 --ignore llama-build
systemctl --user enable --now llama-server.service
```

Rollback:

```bash
systemctl --user stop llama-server.service
systemctl --user enable --now qwen38-fallback.service
```

Do not delete the old fallback unit until the new service has passed
`/health`, `/props`, and `/v1/models`.

The PC2 unit also needs these environment overrides:

```ini
Environment=HARNESS_LLAMA_DISTROBOX=llama-build
Environment=HARNESS_LLAMA_BINARY=/home/jonathon/llama.cpp-distrobox/build/bin/llama-server
Environment=HARNESS_LLAMA_LIBRARY=/home/jonathon/llama.cpp-distrobox/build/bin
Environment=HARNESS_LLAMA_HOST=0.0.0.0
Environment=HARNESS_LLAMA_DEVICE=
```

## Direct-binary mode (native worker)

PC3 has no Distrobox. The canonical helper supports this with
`HARNESS_LLAMA_DIRECT=1`:

```ini
[Service]
Type=simple
Environment=HARNESS_LLAMA_DIRECT=1
Environment=HARNESS_LLAMA_BINARY=%h/.local/share/llama.cpp/bin/llama-server-qwen4
Environment=HARNESS_LLAMA_HOST=0.0.0.0
Environment=HARNESS_LLAMA_DEVICE=
ExecStart=%h/.local/bin/sirius-harness-llama-start
Restart=on-failure
RestartSec=5
TimeoutStopSec=60
LimitNOFILE=1048576
MemoryMax=29G
CPUQuota=800%
TasksMax=256
```

PC3 now runs:

```text
Qwen3.6-35B-A3B-UD-Q4_K_XL
ctx-size 65536
n-cpu-moe 20
```

The old `qwen36-server.service` and `start-qwen36.sh` are retired from startup
but retained for rollback.

Install Vega on PC3:

```text
~/.local/appimages/vega_gtk.appimage
~/.local/share/applications/vega_gtk.desktop
```

PC3's primary client is Lyra:

```text
~/.local/appimages/lyra_electron.appimage
~/.local/share/applications/lyra_electron.desktop
```

Lyra gets its model list through `sirius-harness-modelctl`, which scans the
models tree recursively so subdirectory models such as
`models/qwen3.6-35b-a3b/Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf` are included.

## Family worker PCs

These PCs use the same Lyra-first setup, with Distrobox and the small 4B model:

```text
Distrobox:    llama-build
Binary:       ~/.local/share/llama.cpp/build/bin/llama-server
Model:        Qwen3.5-4B-Q4_K_M.gguf
Context:      16384
Slots:        4
Bind:         0.0.0.0:8080
Unit:         llama-server.service
Helpers:      sirius-harness-llama-start / sirius-harness-modelctl
```

Their units preserve the original `MemoryMax=12G`, `MemoryHigh=10G`,
`CPUQuota=800%`, and `TasksMax=256` limits, plus:

```ini
Environment=HARNESS_LLAMA_DISTROBOX=llama-build
Environment=HARNESS_LLAMA_HOST=0.0.0.0
Environment=HARNESS_LLAMA_DEVICE=Vulkan0
Environment=HARNESS_LLAMA_PARALLEL=4
ExecStop=/usr/bin/podman stop --time 10 --ignore llama-build
```

## Troubleshooting

### `systemctl --user` says inactive, but port 8080 is responding

Another unit or a manual process owns the port. Find it:

```bash
ss -ltnp | grep 8080
systemctl --user status qwen38-fallback.service
podman ps
```

Standardize it by stopping the transient unit and starting
`llama-server.service`, as above. Having the process outside the unit means
model-switch restarts will operate on the wrong process.

### Vega says “No active model detected”

Vega 1.1.82+ starts the on-demand service itself and falls back to the
selected model while it loads, so this message should only appear when the
service really cannot start (the status bar then says why). On older versions
the probe ran before `acquire` had started the server, so a cold start always
looked like a missing model — update Vega.

Vega detects the model from `/props`. The server may return a **full path** in
`model_alias` or `model_path`. Vega 1.1.43+ matches full path, filename, and
stem. Confirm:

```bash
curl -sS http://127.0.0.1:8080/props
```

If `model_alias` is a path, the model must still be under the models tree for
the Models panel to list it.

### Model switch fails

Check, in order:

```bash
systemctl --user status llama-server.service
journalctl --user -u llama-server.service -n 80 --no-pager
~/.local/bin/sirius-harness-modelctl list
```

Common causes:

- `llama-server.service` is not the process on 8080.
- Distrobox name in the start script is wrong.
- Model path is outside the models directory or unreadable.
- Context/GPU configuration is too large for the machine.
- The selected model is a split GGUF and only one shard was selected.

## Related docs

- [Install from scratch and update](setup-from-scratch.md)
- [Rebuilding and testing llama.cpp safely](llama-upgrade.md)
- [Models and providers](models.md)
- [Prerequisites](prerequisites.md)
- [Troubleshooting](troubleshooting.md)
- [Worker pool](worker-pool.md)
