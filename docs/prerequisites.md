# Prerequisites and host setup

Last verified: 2026-12-06 on Wolf-359.

This is the setup guide for the current `sirius-os-harness` stack:

```text
sirius-os-harness
├── Altair Native / Altair host service
├── Vega GTK
├── Lyra Electron
├── Deneb Electron
├── harness-engine / harness-server / harness-cli
└── worker-agent
```

The model server is a host service. The Flatpak apps are sandboxed clients, and
they do not contain llama.cpp or the model files.

## 1. Current architecture

```text
llama.cpp in Distrobox          → 127.0.0.1:8080
Altair host service             → 127.0.0.1:8791
Signed Flatpak repository       → 192.168.50.249:8768/vega
                                 192.168.50.249:8768/lyra
Vega GTK Flatpak                → org.jonathonp3.Vega.Gtk
Lyra Electron Flatpak           → org.siriusos.Lyra.Electron
Worker agents (optional)        → :8765 HTTP, :8764/:8766 UDP
```

Current release targets:

```text
Vega GTK        1.0.10
Lyra Electron   0.1.9
```

The older `sirius-os-localharness` GitHub repository has been deleted and is no
longer a supported install source. A local reference copy is kept at
`/var/home/jonathon/sirius-os-localharness`; it is historical only.

## 2. Host baseline

Verified host:

```text
Host:       Wolf-359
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
flatpak --version
fusermount3 --version
python3 --version
openssl version
gpg --version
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
flatpak remote-add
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
~/.config/local-harness/selected-model.json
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
~/.local/bin/local-harness-llama-start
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
ExecStart=%h/.local/bin/local-harness-llama-start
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
~/.local/bin/local-harness-modelctl list
~/.local/bin/local-harness-modelctl select /path/to/model.gguf
systemctl --user restart llama-server
```

`local-harness-modelctl` writes `selected-model.json`, restarts the unit, waits
for `/health`, and rolls back on failure.

## 4. Harness build prerequisites

The current source tree builds four Rust binaries and the Electron app:

```text
crates/harness-engine
crates/harness-server
crates/harness-cli
apps/altair
apps/vega-gtk
apps/lyra/desktop
apps/deneb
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
cargo build --release -p altair
cargo build --release -p vega-gtk
cargo build --release -p worker-agent
```

### GTK

Vega GTK needs development headers for:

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

Vega's Flatpak packaging also carries current ICU and libspelling runtime
libraries under:

```text
apps/vega-gtk/packaging/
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

The Flatpak target uses the unpacked Electron output:

```text
apps/lyra/desktop/release/linux-unpacked
```

### Flatpak Builder

The host does not have `flatpak-builder` on `PATH`. Use the Builder Flatpak:

```bash
flatpak install flathub org.flatpak.Builder
flatpak run --filesystem=home --command=flatpak-builder org.flatpak.Builder \
  --force-clean --install-deps-from=flathub \
  --repo=REPO --state-dir=STATE BUILD_DIR MANIFEST
```

Required runtimes on this host:

```text
org.gnome.Sdk          51
org.freedesktop.Sdk    25.08
org.electronjs.Electron2.BaseApp 25.08
```

## 5. Install the apps

### Current signed house repository

The current house repository is hosted on the Host:

```text
http://192.168.50.249:8768/vega
http://192.168.50.249:8768/lyra
```

GPG fingerprint:

```text
E805F829BB8B673B9D24C8CAD2BCBD00325CF48B
```

The public key is committed at `deploy/flatpak/sirius-flatpak.asc`:

```bash
gpg --dearmor < deploy/flatpak/sirius-flatpak.asc > /tmp/sirius-flatpak.gpg
```

From a normal desktop terminal:

```bash
flatpak remote-add --user \
  --gpg-import=/tmp/sirius-flatpak.gpg \
  house-vega http://192.168.50.249:8768/vega

flatpak remote-add --user \
  --gpg-import=/tmp/sirius-flatpak.gpg \
  house-lyra http://192.168.50.249:8768/lyra
```

Install or update:

```bash
flatpak install --user house-vega org.jonathonp3.Vega.Gtk
flatpak install --user house-lyra org.siriusos.Lyra.Electron

flatpak update --user org.jonathonp3.Vega.Gtk
flatpak update --user org.siriusos.Lyra.Electron
```

Both the repository summary and app commits are GPG-signed. Unsigned commits are
rejected by Flatpak during install.

If `flatpak remote-add --user` fails with `O_TMPFILE: Read-only file system`,
you are in a sandbox. Use a normal session, or use a writable test installation:

```bash
export FLATPAK_USER_DIR=/var/home/jonathon/Documents/flatpak-user
```

### Legacy GitHub Pages remotes

Both of these are **system** remotes, not user remotes:

```text
local-harness
  https://jonathonp3.github.io/sirius-os-harness/local-harness/

local-harness-gtk
  https://jonathonp3.github.io/sirius-os-harness/local-harness-gtk/
```

What they actually are:

- `local-harness` still serves an old static repository containing
  `app/org.jonathonp3.LocalHarness/x86_64/stable`. That is the deleted legacy
  LocalHarness app, not Vega or Lyra. GitHub Pages kept serving the old files
  after the repository was deleted.
- `local-harness-gtk` now returns HTTP 404 for its summary. Flatpak reports
  `GPG verification enabled, but no summary found`.

Neither remote is a source for Vega GTK or Lyra Electron. The installed Vega and
Lyra builds came from the side-loaded `gtk-origin` and `electron-origin`
origins.

Do not use `flatpak remote-ls --user` to inspect these; that queries the user
installation and returns nothing even when the system remotes exist. Use:

```bash
flatpak remotes --columns=name,url,options
flatpak remote-ls local-harness
```

The current signed sources are the user remotes `house-vega` and `house-lyra`
described above. They are not configured by default on this host; follow the
`flatpak remote-add --user` commands before installing from them.

Optional cleanup of the dead legacy remotes:

```bash
sudo flatpak remote-delete local-harness-gtk
sudo flatpak remote-delete local-harness
```

Removing them deletes only the stale remote configuration; it does not remove
the old LocalHarness app if one is installed.

### App IDs

```text
Vega GTK                org.jonathonp3.Vega.Gtk
Lyra Electron           org.siriusos.Lyra.Electron
Altair Native           org.siriusos.Altair.Native
Deneb Electron          org.siriusos.Deneb.Electron
```

The current host has older side-loaded builds:

```text
Vega GTK        1.0.1   gtk-origin
Lyra Electron   0.1.0   electron-origin
```

Replace them with the current signed repository builds rather than copying old
bundles forward.

## 6. Altair host service

Altair is the host-side harness service. It is separate from Vega and Lyra and
runs outside Flatpak.

Binary:

```text
~/.local/bin/altair
```

Unit:

```text
~/.config/systemd/user/altair.service
```

Current unit:

```ini
[Unit]
Description=Altair harness
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=%h/.local/bin/altair serve --port 8791
Restart=on-failure
RestartSec=3
Environment=HARNESS_PROVIDER_DIR=%h/.config/altair
Environment=HARNESS_PROFILE_FILE=%h/.config/altair/profile
Environment=HARNESS_REGISTRY=%h/.local/share/altair/models.json
Environment=HARNESS_MCP=%h/.config/altair/mcp.json
Environment=ALTAIR_UI_DIR=%h/.local/share/altair/ui
Environment=HARNESS_RESTART_UNIT=altair
EnvironmentFile=-%h/.config/local-harness/secrets.env

[Install]
WantedBy=default.target
```

Required paths:

```text
~/.config/altair/profile
~/.config/altair/provider.json
~/.config/altair/mcp.json
~/.local/share/altair/models.json
~/.local/share/altair/ui
```

Start:

```bash
systemctl --user daemon-reload
systemctl --user enable --now altair
systemctl --user status altair
curl -s http://127.0.0.1:8791/api/health
```

### Profile must exist

The current host had a crash loop because `~/.config/altair/profile` named a
profile that was missing from `~/.local/share/altair/models.json`:

```text
Error: profile `deepseek-v4.1-flash` not found
```

Choose a profile present in the registry:

```bash
grep -n '"' ~/.local/share/altair/models.json | head
printf 'deepseek-chat\n' > ~/.config/altair/profile
systemctl --user restart altair
```

Or add the intended `deepseek-v4.1-flash` entry to the registry. Do not leave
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
    "command": "/usr/bin/flatpak-spawn",
    "args": ["--host", "%h/.local/bin/photocraft-design-mcp"]
  }
}
```

The `%h` path expands to the host home inside Flatpak, so `flatpak-spawn --host`
can launch the host binary.

MCP configuration locations:

```text
Vega:    ~/.harness/mcp.json
Lyra:    ~/.config/lyra/mcp.json
Lyra Flatpak: ~/.config/lyra/mcp-flatpak.json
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
spec:   /var/home/jonathon/Documents/flatpak-build/flatpak-mcp-simple.spec.json
result: design_check.valid=true, score=100
output: /var/home/jonathon/Documents/flatpak-build/flatpak-mcp-test.png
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

## 9. Publish a Flatpak repository

This section is for rebuilding or moving the hosted repository.

### GPG key

```bash
export GNUPGHOME="$HOME/.config/sirius-flatpak-gpg"
mkdir -p "$GNUPGHOME"
chmod 700 "$GNUPGHOME"

gpg --batch --passphrase '' --quick-gen-key \
  'Sirius House Flatpak <flatpak@sirius.local>' ed25519 sign 0

gpg --list-secret-keys --with-colons | awk -F: '/^fpr:/{print $10; exit}'
```

Export the public key:

```bash
gpg --armor --export > sirius-flatpak.asc
gpg --export "$(gpg --list-secret-keys --with-colons | \
  awk -F: '/^fpr:/{print $10; exit}')" > sirius-flatpak.gpg

KEY=$(gpg --list-secret-keys --with-colons | \
  awk -F: '/^fpr:/{print $10; exit}')
```

### Build and sign

Build the app commit into a repo, then sign both the commits and repository
summary:

```bash
flatpak build-export --gpg-sign="$KEY" --gpg-homedir="$GNUPGHOME" \
  REPO APP_DIR

flatpak build-sign --gpg-sign="$KEY" --gpg-homedir="$GNUPGHOME" REPO
flatpak build-update-repo --gpg-sign="$KEY" --gpg-homedir="$GNUPGHOME" REPO
```

Signing only `summary` is not enough. Flatpak rejects app commits with:

```text
GPG verification enabled, but no signatures found
```

### Host the repository

Current tree:

```text
/var/home/jonathon/Documents/flatpak-host/vega
/var/home/jonathon/Documents/flatpak-host/lyra
```

Unit:

```ini
[Unit]
Description=Sirius Flatpak repository
After=default.target

[Service]
Type=simple
WorkingDirectory=/var/home/jonathon/Documents/flatpak-host
ExecStart=/usr/bin/python3 -m http.server 8768 --bind 0.0.0.0
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now sirius-flatpak-repo
curl -sI http://127.0.0.1:8768/vega/summary
```

The current repo is LAN HTTP. GPG authenticates metadata and commits, but the
transport is not confidential. Add TLS or a VPN before exposing it beyond the
LAN.

## 10. Optional worker agent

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

## 11. Verification

### Services

```bash
systemctl --user status llama-server
systemctl --user status altair
systemctl --user status sirius-flatpak-repo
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
~/.local/bin/local-harness-modelctl list
```

### Flatpak

```bash
flatpak list --columns=application,version,origin,branch
flatpak remotes --columns=name,url
flatpak update --user house-vega org.jonathonp3.Vega.Gtk
flatpak update --user house-lyra org.siriusos.Lyra.Electron
```

### Updates

```bash
./target/release/altair --update
```

Expected current content version:

```text
2026-12-06.3
```

## 12. Current host deviations

These are real state notes so a new session does not guess:

- The legacy `sirius-os-localharness` GitHub repository was deleted. The local
  copy under `/var/home/jonathon/sirius-os-localharness` is reference material,
  not a supported install or update source.
- `altair.service` was crash-looping on `deepseek-v4.1-flash` not existing in
  the Altair registry at last verification.
- Vega/Lyra installed versions are older than current releases.
- `local-harness` and `local-harness-gtk` remotes returned no refs.
- The signed repository test used a writable
  `FLATPAK_USER_DIR=/var/home/jonathon/Documents/flatpak-user` because the
  default Flatpak user directory was read-only in the agent sandbox.

## Related

- [Installation](install.md)
- [Models and providers](models.md)
- [Update features](updates.md)
- [Plugins](plugins.md)
- [Worker agent](worker-agent.md)
- [Worker pool](worker-pool.md)
- [Troubleshooting](troubleshooting.md)
