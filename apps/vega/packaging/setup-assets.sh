#!/bin/bash
# Install Vega's model helpers, MCP examples, plugins, and skills for the current user.
set -euo pipefail
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -d "$SELF_DIR/assets" ]; then ASSETS="$SELF_DIR/assets"; else ASSETS="$SELF_DIR/../assets"; fi
HOME="${HOME:?HOME is not set}"
BIN="$HOME/.local/bin"
HARNESS="$HOME/.harness"
CONFIG="$HOME/.config/sirius-harness"
UNIT="$HOME/.config/systemd/user"

install -Dm755 "$ASSETS/helpers/sirius-harness-modelctl" "$BIN/sirius-harness-modelctl"
install -Dm755 "$ASSETS/helpers/sirius-harness-llama-start" "$BIN/sirius-harness-llama-start"
install -Dm755 "$ASSETS/helpers/sirius-vision-critique" "$BIN/sirius-vision-critique"
install -Dm755 "$ASSETS/helpers/sirius-harness-health" "$BIN/sirius-harness-health"
if [ -x "$ASSETS/helpers/sirius-runner" ]; then
  install -Dm755 "$ASSETS/helpers/sirius-runner" "$BIN/sirius-runner"
fi

mkdir -p "$HARNESS/examples" "$CONFIG/plugins" "$CONFIG/skills" "$UNIT"
for file in mcp.json mcp-http.json mcp_echo.py mcp_http.py; do
  install -Dm644 "$ASSETS/mcp/$file" "$HARNESS/examples/$file"
done
if [ ! -f "$HARNESS/mcp.json" ]; then
  printf '{"servers":[]}\n' > "$HARNESS/mcp.json"
fi

for plugin in "$ASSETS"/plugins/*; do
  [ -d "$plugin" ] || continue
  name="$(basename "$plugin")"
  [ -e "$CONFIG/plugins/$name" ] || cp -a "$plugin" "$CONFIG/plugins/$name"
done
if [ ! -f "$CONFIG/plugins/registry.json" ]; then
  install -Dm644 "$ASSETS/plugins-registry.json" "$CONFIG/plugins/registry.json"
else
  # An existing registry must gain new bundled plugins without overwriting the
  # user's own entries, versions or enabled flags.
  python3 - "$ASSETS/plugins-registry.json" "$CONFIG/plugins/registry.json" <<'PY'
import json
import sys

bundled_path, current_path = sys.argv[1], sys.argv[2]
try:
    bundled = json.load(open(bundled_path, encoding="utf-8"))
    current = json.load(open(current_path, encoding="utf-8"))
except Exception:
    raise SystemExit(0)

entries = {
    plugin.get("name"): plugin
    for plugin in current.get("plugins", [])
    if isinstance(plugin, dict) and plugin.get("name")
}
added = 0
for plugin in bundled.get("plugins", []):
    name = plugin.get("name")
    if name and name not in entries:
        entries[name] = plugin
        added += 1
if added:
    current["plugins"] = list(entries.values())
    with open(current_path, "w", encoding="utf-8") as handle:
        json.dump(current, handle, indent=2)
        handle.write("\n")
PY
fi

for skill in "$ASSETS"/skills/*; do
  [ -d "$skill" ] || continue
  name="$(basename "$skill")"
  [ -e "$CONFIG/skills/$name" ] || cp -a "$skill" "$CONFIG/skills/$name"
done

if [ ! -f "$UNIT/llama-server.service" ]; then
  install -Dm644 "$ASSETS/helpers/llama-server.service" "$UNIT/llama-server.service"
fi
# The default context window lives in a drop-in so a local edit survives an
# upgrade. Without it a fresh install runs at the launcher's own default and
# the prompt budget no longer matches the KV cache the card can hold.
if [ ! -f "$UNIT/llama-server.service.d/20-ctx.conf" ]; then
  install -Dm644 "$ASSETS/helpers/llama-server.service.d/20-ctx.conf" "$UNIT/llama-server.service.d/20-ctx.conf"
fi
systemctl --user daemon-reload 2>/dev/null || true
# The apps start the service when they open and stop it when they close, so it
# is registered but not enabled at boot. For an always-on service:
#   systemctl --user enable --now llama-server.service
systemctl --user disable llama-server.service 2>/dev/null || true

echo "Vega setup installed"
echo "  modelctl:  $BIN/sirius-harness-modelctl"
echo "  llama:     $BIN/sirius-harness-llama-start"
echo "  MCP:       $HARNESS/mcp.json"
echo "  plugins:   $CONFIG/plugins"
echo "  skills:    $CONFIG/skills"
