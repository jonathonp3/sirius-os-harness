# Prerequisites and host setup

Last verified: 2026-12-06 on <host>.

This is the setup guide for the current `sirius-os-harness` stack:

```text
sirius-os-harness
├── Altair
├── Vega
├── Lyra
├── Deneb
├── Harness desktop host service (shared desktop backend)
├── harness-engine / harness-server / harness-cli
└── worker-agent
```

The model server is a host service. The apps are clients over loopback, and
they do not contain llama.cpp or the model files.

## 1. Current architecture

```text
llama.cpp in Distrobox          → 127.0.0.1:8080
Harness desktop host service    → 127.0.0.1:8791
Gearlever update feed           → github.com/jonathonp3/sirius-os-harness
Vega / Lyra                     → AppImage from the `latest` release
Worker agents (optional)        → :8765 HTTP, :8764/:8766 UDP
```

Current release targets:

```text
Vega    1.2.62
Lyra    0.2.131
```

## 2. Host baseline

Verified host:

```text
Host:       <host>
OS:         Fedora Linux 45 Silverblue/BlueBuild
Desktop:    GNOME on Wayland
User:       jonathon
Home:       /var/home/jonathon
Linger:     enabled
```

Required host packages are already present on this machine:

```bash
podman --version
distrobox --version
fusermount3 --version
python3 --version
openssl version
```

`podman`, `distrobox`, `fuse`, `fuse-libs`, and `fusermount3` are installed. Do
not layer them again on Silverblue.

Check:

```bash
rpm -q fuse fuse-libs
command -v fusermount3
```

Allow user services to keep running without an active login:

```bash
loginctl enable-linger "$USER"
loginctl show-user "$USER" -p Linger
```

The current host reports `Linger=yes`.

### Sandbox warning

The agent sandbox has `/run/user/1000` mounted read-only. These commands fail
from inside it:

```text
podman
distrobox
```

Run them from a normal desktop terminal. The model server and repository
service can still be checked over HTTP from the sandbox.

## 3. llama.cpp in Distrobox

### Container

The service expects a Distrobox container named exactly `llama-dev`:

```bash
distrobox create \
  --name llama-dev \
  --image registry.fedoraproject.org/fedora:latest
```

Enter it and install build dependencies:

```bash
distrobox enter llama-dev
sudo dnf install -y \
  git cmake gcc-c++ make \
  vulkan-loader-devel vulkan-tools glslc \
  openssl-devel python3
```

Verify the Vulkan toolchain:

```bash
vulkaninfo --summary
glslc --version
```

### Build

The wrappers use this path:

```text
~/.local/share/llama.cpp
~/.local/share/llama.cpp/build/bin/llama-server
```

Clone and build:

```bash
git clone https://github.com/ggml-org/llama.cpp \
  ~/.local/share/llama.cpp

cd ~/.local/share/llama.cpp
cmake -S . -B build \
  -DCMAKE_BUILD_TYPE=Release \
  -DGGML_VULKAN=ON
cmake --build build -j"$(nproc)"
```

If a CMake cache points at a stale mount path, use a clean build directory:

```bash
cmake -S . -B build-new \
  -DCMAKE_BUILD_TYPE=Release \
  -DGGML_VULKAN=ON
cmake --build build-new -j"$(nproc)"
```

### Models

Models live in:

```text
~/.local/share/llama.cpp/models
```

Current host selection:

```text
Qwen3.8-9B-Q4_K_M.gguf
```

Selected-model state:

```text
~/.config/sirius-harness/selected-model.json
```

Current content:

```json
{
  "path": "/var/home/jonathon/.local/share/llama.cpp/models/Qwen3.8-9B-Q4_K_M.gguf",
  "alias": "Qwen3.8-9B-Q4_K_M",
  "name": "Qwen3.8-9B-Q4_K_M"
}
```

The wrapper still falls back to `Qwen3.5-9B-Q4_K_M.gguf` if the selected file is
missing. Keep that fallback or change both the wrapper and the model controller
deliberately.

### Wrapper

Current executable:

```text
~/.local/bin/sirius-harness-llama-start
```

It starts:

```text
llama-server
--host 127.0.0.1
--port 8080
--ctx-size 16384
--device Vulkan0
--flash-attn on
--jinja
--threads 8
--predict 4096
--parallel 1
--cors-origins localhost
```

GPU layer selection:

```text
30B model  → 24 layers
9B/7B/2B  → 99 layers
other     → 24 layers
```

### Unit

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

Enable it:

```bash
systemctl --user daemon-reload
systemctl --user enable --now llama-server
systemctl --user status llama-server
curl -sS http://127.0.0.1:8080/health
```

### Model switching

```bash
~/.local/bin/sirius-harness-modelctl list
~/.local/bin/sirius-harness-modelctl select /path/to/model.gguf
systemctl --user restart llama-server
```

`sirius-harness-modelctl` writes `selected-model.json`, restarts the unit, waits
for `/health`, and rolls back on failure.

For the full host/PC2 unit, script, model, and troubleshooting reference, see
[llama.cpp and systemd setup](llama-service.md).

## 4. Harness build prerequisites

The current source tree contains the shared crates, the desktop backend, and
the four app front ends:

```text
crates/harness-engine
crates/harness-server
crates/harness-cli
apps/deneb          # Deneb and the shared harness-desktop backend
apps/altair         # Altair
apps/vega
apps/lyra/desktop   # Lyra
crates/worker-agent
```

### Rust

Install a current stable Rust toolchain with `rustup` or the distro package.
The workspace uses the lockfile in the repository root:

```bash
cd /var/home/jonathon/sirius-os-harness
cargo build --release
```

Focused builds:

```bash
cargo build --release -p harness-desktop
cargo build --release -p altair
cargo build --release -p vega
cargo build --release -p worker-agent
```

The shared desktop backend is the `harness-desktop` crate and binary. The
Electron packages and the standalone host service use that path. For one-shot
runs without a GUI, use `harness-desktop headless "<task>"`; `headless --json`
emits NDJSON. See [Headless runs](headless.md).

### GTK

Vega needs development headers for:

```text
GTK 4
libadwaita
GtkSourceView 5
libspelling
```

On Fedora:

```bash
sudo dnf install -y \
  gtk4-devel libadwaita-devel \
  gtksourceview5-devel libspelling-devel
```

Vega's packaging also carries current ICU and libspelling runtime
libraries under:

```text
apps/vega/packaging/
```

Refresh those when the Vega binary or its GTK dependencies change.

### Node and Electron

Lyra and Deneb use Node, pnpm, Electron, and Vite:

```bash
node --version
pnpm --version
```

Install and build Lyra:

```bash
cd apps/lyra/desktop
pnpm install
pnpm run build
pnpm exec electron-builder --linux AppImage
```

The AppImage is built from the unpacked Electron output:

```text
apps/lyra/desktop/release/linux-unpacked
```

## 5. Install the apps

### AppImages

Each app is a single AppImage from one consolidated release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

```bash
chmod +x ~/Downloads/Vega-*.AppImage
~/Downloads/Vega-*.AppImage
```

Updating is handled by Gearlever or another AppImage update tool; the assets
carry embedded zsync information. See [Installation](install.md).

### App IDs

```text
Vega                    org.siriusos.Vega
Lyra                    org.siriusos.Lyra
Altair                  org.siriusos.Altair
Deneb                   org.siriusos.Deneb
```

These names are the app IDs and match the short product names and the AppImage
prefixes.

## 6. Harness desktop host service

The harness desktop host service is the host-side harness service. It is
separate from the four desktop apps and is built from the shared
`harness-desktop` crate. It uses the `harness-desktop` data paths under
`~/.config/harness-desktop` and `~/.local/share/harness-desktop`.

Binary:

```text
~/.local/bin/harness-desktop
~/.local/bin/harness
```

Unit:

```text
~/.config/systemd/user/harness-desktop.service
```

Current unit:

```ini
[Unit]
Description=Harness desktop host service
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=%h/.local/bin/harness-desktop serve --port 8791
Restart=on-failure
RestartSec=3
Environment=HARNESS_PROVIDER_DIR=%h/.config/harness-desktop
Environment=HARNESS_PROFILE_FILE=%h/.config/harness-desktop/profile
Environment=HARNESS_REGISTRY=%h/.local/share/harness-desktop/models.json
Environment=HARNESS_MCP=%h/.config/harness-desktop/mcp.json
Environment=HARNESS_UI_DIR=%h/.local/share/harness-desktop/ui
Environment=HARNESS_RESTART_UNIT=harness-desktop
EnvironmentFile=-%h/.config/sirius-harness/secrets.env

[Install]
WantedBy=default.target
```

Required paths:

```text
~/.config/harness-desktop/profile
~/.config/harness-desktop/provider.json
~/.config/harness-desktop/mcp.json
~/.local/share/harness-desktop/models.json
~/.local/share/harness-desktop/ui
```

Start:

```bash
systemctl --user daemon-reload
systemctl --user enable --now harness-desktop
systemctl --user status harness-desktop
curl -s http://127.0.0.1:8791/api/health
```

### Profile must exist

The current host had a crash loop because `~/.config/harness-desktop/profile` named a
profile that was missing from `~/.local/share/harness-desktop/models.json`:

```text
Error: profile `deepseek-flash-latest` not found
```

Choose a profile present in the registry:

```bash
grep -n '"' ~/.local/share/harness-desktop/models.json | head
printf 'deepseek-chat\n' > ~/.config/harness-desktop/profile
systemctl --user restart harness-desktop
```

Or add the intended `deepseek-flash-latest` entry to the registry. Do not leave
the profile and registry out of sync.

## 7. MCP and PhotoCraft

PhotoCraft is a host MCP server exposed to the apps. The executable must exist on
the host:

```text
~/.local/bin/photocraft-design-mcp
```

The bundled plugin manifest already uses:

```json
{
  "mcp": {
    "name": "photocraft",
    "command": "%h/.local/bin/photocraft-design-mcp",
    "args": []
  }
}
```

`%h` expands to the user's home. The AppImage launches the command directly,
so the manifest names the binary rather than a sandbox wrapper.

MCP configuration locations:

```text
Vega:    ~/.harness/mcp.json
Lyra:    ~/.config/lyra/mcp.json
Lyra: ~/.config/lyra/mcp.json
Altair:  ~/.config/altair/mcp.json
```

Verify a real tool call, not just the config:

```bash
# Backend status, using the running app's token
curl -H "Authorization: Bearer <token>" \
  http://127.0.0.1:8791/api/mcp/status
```

The last verified successful PhotoCraft call used a fixed spec file:

```text
tool:   mcp__photocraft__run_spec
spec:   /var/home/jonathon/Documents/mcp-specs/photocraft.spec.json
result: design_check.valid=true, score=100
output: /var/home/jonathon/Documents/mcp-specs/photocraft.png
```

## 8. Signed content updates

Content updates are independent of app updates.

Manifest:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-updates/updates.json
```

Pinned Ed25519 public key:

```text
4b20663046e42d7f22eaea034fc6eb7595b9d3b1e3e93b9852377ef0430c3350
```

Current content state:

```text
version: 2026-12-06.3
archive: content-2026-12-06.3.tar.gz
sha256:  5c1ba54d00756730becee9b8912a454bde0144fdaef282f5673a507f85b6f7ea
```

The app verifies the Ed25519 manifest signature, then the archive SHA-256, then
installs skills/plugins. A missing or invalid signature aborts the update.

Publisher-only private key:

```text
~/.config/sirius-update/ed25519.pem    mode 600
```

Never commit this key.

## 9. Optional worker agent

Worker nodes need the same llama.cpp model service plus the worker agent.

Build:

```bash
cd /var/home/jonathon/sirius-os-harness
cargo build --release -p worker-agent
install -Dm755 target/release/worker-agent \
  ~/.local/bin/sirius-worker-agent
```

Config:

```text
~/.config/sirius-worker-agent/config.json
```

Service:

```text
sirius-worker-agent.service
```

Ports:

```text
8765/tcp   worker HTTP API
8764/udp   discovery query response
8766/udp   discovery announcement
```

The agent may use an optional bearer token. See
[Worker agent](worker-agent.md) and [Worker pool](worker-pool.md) for the full
schema, resource guards, passive-media behavior, and game preemption.

The pool is only safe to use when:
- the local model is responding;
- the machine is not running a protected game;
- the user is not actively using the machine in a way the guards reject;
- leases/capacity are respected.

## 10. Verification

### Services

```bash
systemctl --user status llama-server
systemctl --user status harness-desktop
```

### Endpoints

```bash
curl -s  http://127.0.0.1:8080/health
curl -s  http://127.0.0.1:8791/api/health
curl -sI http://127.0.0.1:8768/vega/summary
```

### Model

```bash
curl -s http://127.0.0.1:8080/v1/models
~/.local/bin/sirius-harness-modelctl list
```

### Updates

```bash
./target/release/harness-desktop --update
```

Expected current content version:

```text
2026-12-06.3
```

## 12. Namespace

Every path uses the `sirius-harness` name:

```text
~/.config/sirius-harness
~/.local/share/sirius-harness
~/.local/bin/sirius-harness-modelctl
~/.local/bin/sirius-harness-llama-start
~/.local/bin/sirius-harness-health
content/plugins
content/skills
```

The old `local-harness` tree and helper names are gone; there is no migration
step and no compatibility symlink. The only legacy name still accepted is
`HARNESS_SECRETS`-style environment overrides, which are current.

## 13. Current host deviations

These are real state notes so a new session does not guess:

- `harness-desktop.service` was crash-looping on a selected profile not existing
  in the host-service registry at last verification.
- Vega/Lyra installed versions are older than current releases.

## Related

- [Installation](install.md)
- [Models and providers](models.md)
- [Update features](updates.md)
- [Plugins](plugins.md)
- [Worker agent](worker-agent.md)
- [Worker pool](worker-pool.md)
- [Troubleshooting](troubleshooting.md)
