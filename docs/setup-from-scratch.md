# Install from scratch, and update

Everything needed for a working local model service, in the order the pieces
depend on each other. Written to be run top to bottom on a fresh
Fedora-family VM with podman; each step ends with a check that must pass
before the next one is meaningful.

If a check fails, stop there — the [troubleshooting](#troubleshooting) section
names the command that explains why.

## What you end up with

| Path | What it is |
| --- | --- |
| `~/.local/share/llama.cpp/build/bin/llama-server` | the built server, shared into the container's home |
| `~/.local/bin/sirius-harness-llama-start` | starts the server with the selected model |
| `~/.local/bin/sirius-harness-modelctl` | installs, lists, selects and benchmarks models |
| `~/.local/bin/sirius-harness-health` | host and model health snapshot, `--bench` for throughput |
| `~/.config/systemd/user/llama-server.service` | the user unit that keeps it running |
| `~/.config/systemd/user/llama-server.service.d/20-ctx.conf` | default context window |
| `~/.config/sirius-harness/selected-model.json` | the model the service loads |
| `~/.local/share/llama.cpp/models/` | model files |

## 1. Host prerequisites

Check what is already there first — Silverblue ships podman and distrobox, and
`rpm-ostree install` errors on a package that is already present:

```bash
command -v podman distrobox git curl python3
```

Install only what is missing:

```bash
# Immutable hosts (Silverblue / Wolf OS)
sudo rpm-ostree install fuse fuse-libs
sudo systemctl reboot

# Traditional Fedora
sudo dnf install -y podman distrobox fuse fuse-libs git curl python3
```

Then let the user service survive logout and start at boot:

```bash
loginctl enable-linger "$USER"
loginctl show-user "$USER" --property=Linger
```

Check: the last command prints `Linger=yes`.

## 2. Clone the repository

```bash
git clone https://github.com/jonathonp3/sirius-os-harness.git
cd sirius-os-harness
```

Every path below is relative to this checkout until the helpers are installed.

## 3. Build llama.cpp inside Distrobox

The server runs inside a container, so it is built there. Distrobox shares
your home directory, which is why the host can execute the resulting binary.

```bash
distrobox create --name llama-dev \
  --image registry.fedoraproject.org/fedora-toolbox:latest
distrobox enter llama-dev -- bash
```

Inside the container:

```bash
sudo dnf install -y \
    gcc-c++ glslc make cmake git openssl-devel \
    vulkan-loader-devel vulkan-tools spirv-headers-devel vulkan-headers \
    mesa-vulkan-drivers

vulkaninfo --summary | head        # must list your GPU
```

Then build into the shared home directory:

```bash
mkdir -p ~/.local/share
git clone https://github.com/ggml-org/llama.cpp.git ~/.local/share/llama.cpp
cd ~/.local/share/llama.cpp

pwd -P        # must print /home/... or /var/home/..., never /run/host/...
cmake -B build -DGGML_VULKAN=ON
cmake --build build -j"$(nproc)"
exit
```

The `pwd -P` check matters: building through the `/run/host/...` path produces
a binary the service cannot find later. If it prints that path, leave and
re-enter the container before configuring.

Check, back on the host:

```bash
~/.local/share/llama.cpp/build/bin/llama-server --version
```

### Testing in a VM without a GPU

Everything still works, just on the CPU. Build without Vulkan and stop the
launcher asking for a Vulkan device:

```bash
cmake -B build -DGGML_VULKAN=OFF
cmake --build build -j"$(nproc)"
```

Then, after step 4, add the device override to the context drop-in:

```bash
printf 'Environment=HARNESS_LLAMA_DEVICE=\n' \
  >> ~/.config/systemd/user/llama-server.service.d/20-ctx.conf
systemctl --user daemon-reload
```

Throughput will be low; steps 1–11 still pass, which is the point of testing
the guide in a VM.

## 4. Install the helpers and the systemd unit

One script installs everything user-level, in this order: helpers → MCP
examples → plugins and skills (only where absent) → unit and context drop-in
(only where absent) → `daemon-reload` → `disable`.

```bash
apps/vega-gtk/packaging/setup-assets.sh
```

Lyra's `apps/lyra/packaging/setup-assets.sh` is the same content; running
either is enough.

The order is not cosmetic: the unit's `ExecStart` points at
`~/.local/bin/sirius-harness-llama-start`, so the helper must exist before the
unit is enabled.

Check:

```bash
systemctl --user is-enabled llama-server.service
ls -l ~/.local/bin/sirius-harness-modelctl ~/.local/bin/sirius-harness-llama-start ~/.local/bin/sirius-harness-health
```

The unit is registered but deliberately **not enabled at boot**: Vega and Lyra
take a lease while they are open, which starts the service, and release it when
they close, which stops it — so the model does not hold VRAM while no app is
running. To keep it always-on instead:

```bash
systemctl --user enable --now llama-server
```

## 5. Install a model and start the service

```bash
~/.local/bin/sirius-harness-modelctl install owner/repo NAME-00001-of-000NN.gguf
~/.local/bin/sirius-harness-modelctl list
```

Pick the model and let the helper restart the service:

```bash
~/.local/bin/sirius-harness-modelctl select \
  ~/.local/share/llama.cpp/models/<path>/NAME-00001-of-000NN.gguf
```

`select` writes `selected-model.json`, restarts the unit, waits up to two
minutes for `/health`, and rolls back to the previous model if it does not
come up — so a model that does not fit the card leaves you on the old one.

If you already have a GGUF, copy it under
`~/.local/share/llama.cpp/models/` and select it; `select` refuses files
outside that tree.

Check:

```bash
systemctl --user status llama-server.service --no-pager
curl -fsS http://127.0.0.1:8080/health
curl -fsS http://127.0.0.1:8080/props | head -c 300; echo
```

Expect `active (running)`, `{"status":"ok"}`, and a `/props` body naming the
model, `n_ctx`, and `total_slots`.

## 6. Verify with the health check

```bash
~/.local/bin/sirius-harness-health
~/.local/bin/sirius-harness-health --bench
```

The first prints service state, `/health`, `/props`, and host state. The second
measures prefill and decode throughput, cold and warm, and records one line in
`~/.local/share/sirius-harness/llama-health.jsonl`. See
[Tunables and rebuilds](tunables.md#measure-before-and-after-tuning) for the
fields.

## 7. Install an app (optional)

Download the AppImage from the consolidated release, make it executable, and
run it. The app finds the service already running; nothing else to configure.

```bash
chmod +x VegaGtk-*.AppImage
./VegaGtk-*.AppImage
```

If you would rather use an app's own installer (for example on a machine where
the repository was not cloned), it ships the identical `setup-assets.sh`:
`/usr/share/vega/setup-assets.sh` for Vega GTK, `resources/setup-assets.sh`
inside the Lyra AppImage. See [Installation](install.md).

## Fresh-VM checklist

| # | Check | Command | Expected |
| --- | --- | --- | --- |
| 1 | linger on | `loginctl show-user "$USER" --property=Linger` | `Linger=yes` |
| 2 | container exists | `distrobox list` | a `llama-dev` row |
| 3 | GPU visible in container | `distrobox enter llama-dev -- vulkaninfo --summary` | your GPU listed |
| 4 | server built | `~/.local/share/llama.cpp/build/bin/llama-server --version` | version line |
| 5 | helpers installed | `ls ~/.local/bin/sirius-harness-*` | modelctl, llama-start, health |
| 6 | unit registered | `systemctl --user is-enabled llama-server` | `disabled` (apps start it) |
| 7 | model selected | `cat ~/.config/sirius-harness/selected-model.json` | a `path` that exists |
| 8 | service up | open the app, then `systemctl --user is-active llama-server` | `active` while an app is open |
| 9 | API answers | `curl -fsS 127.0.0.1:8080/health` | `{"status":"ok"}` |
| 10 | health helper | `~/.local/bin/sirius-harness-health` | sections filled, no errors |
| 11 | benchmark | `~/.local/bin/sirius-harness-health --bench` | two runs, non-zero tok/s |

## Updating

### llama.cpp

Before switching to a newer llama.cpp, follow
[Rebuilding and testing llama.cpp safely](llama-upgrade.md). A newer commit can
be slower or fail to load; that procedure builds a candidate beside the running
one and measures it before you commit to it.

Rebuild inside the container, then restart the unit. Wiping `build/` is safe —
it is generated — and avoids stale CMake state after a pull.

```bash
distrobox enter llama-dev -- bash

cd ~/.local/share/llama.cpp
pwd -P                       # still the host path, not /run/host
git pull
rm -rf build
cmake -B build -DGGML_VULKAN=ON
cmake --build build -j"$(nproc)"
exit
```

Then:

```bash
systemctl --user restart llama-server
systemctl --user status llama-server --no-pager
~/.local/bin/sirius-harness-health --bench
```

Compare the benchmark with your previous line in `llama-health.jsonl`: decode
tok/s should not regress after a llama.cpp update. If it does, the previous
binary is still reachable by rebuilding the old commit.

### Helpers and unit

Re-run the installer. It overwrites the helpers (`modelctl`, `llama-start`,
`vision-critique`, `health`) every time, but leaves an existing unit, context
drop-in, plugin or skill alone so local edits survive:

```bash
apps/vega-gtk/packaging/setup-assets.sh
```

To pick up a **changed** unit, compare and copy deliberately:

```bash
diff ~/.config/systemd/user/llama-server.service \
     apps/vega-gtk/assets/helpers/llama-server.service
install -Dm644 apps/vega-gtk/assets/helpers/llama-server.service \
  ~/.config/systemd/user/llama-server.service
install -Dm644 apps/vega-gtk/assets/helpers/llama-server.service.d/20-ctx.conf \
  ~/.config/systemd/user/llama-server.service.d/20-ctx.conf
systemctl --user daemon-reload
systemctl --user restart llama-server
```

### Apps and content

Apps update through Gearlever, which replaces the AppImage in place. Plugins
and skills update separately, on app start, from the signed
`latest-updates` release — no action beyond restarting the app.

## Troubleshooting

| Symptom | Command | Likely cause |
| --- | --- | --- |
| unit fails immediately | `journalctl --user -u llama-server -n 60` | helper missing, model missing, or VRAM |
| `llama model not found` | `cat ~/.config/sirius-harness/selected-model.json` | model moved or never selected |
| `llama-server: not found` | `ls -l ~/.local/share/llama.cpp/build/bin/` | step 3 built into the wrong path |
| no Vulkan device | `distrobox enter llama-dev -- vulkaninfo --summary` | missing `mesa-vulkan-drivers`, or GPU not passed to distrobox |
| starts then dies | `journalctl --user -u llama-server -n 100` | context too large for the card |
| health times out | `~/.local/bin/sirius-harness-health` | server still loading a large model; wait, then re-check |
| `failed to initialize Vulkan` | `journalctl --user -u llama-server -n 40` | VM or host without a GPU; see the VM note in step 3 |

Context is the first thing to lower when a model does not fit: set `ctx_size`
in `selected-model.json`, or edit `HARNESS_LLAMA_CTX` in the drop-in. Lowering
it trades prompt budget for VRAM; the log search in
[llama.cpp and systemd setup](llama-service.md) covers the per-model cost.
