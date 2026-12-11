#!/bin/bash
# Install Vega's model helpers, MCP examples, plugins, and skills for the current user.
set -euo pipefail
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -d "$SELF_DIR/assets" ]; then ASSETS="$SELF_DIR/assets"; else ASSETS="$SELF_DIR/../assets"; fi
HOME="${HOME:?HOME is not set}"
BIN="$HOME/.local/bin"
HARNESS="$HOME/.harness"
CONFIG="$HOME/.config/sirius-harness"
LEGACY_CONFIG="$HOME/.config/local-harness"
UNIT="$HOME/.config/systemd/user"

if [ ! -e "$CONFIG" ] && [ -d "$LEGACY_CONFIG" ]; then
  cp -a "$LEGACY_CONFIG" "$CONFIG"
fi

install -Dm755 "$ASSETS/helpers/sirius-harness-modelctl" "$BIN/sirius-harness-modelctl"
install -Dm755 "$ASSETS/helpers/sirius-harness-llama-start" "$BIN/sirius-harness-llama-start"
install -Dm755 "$ASSETS/helpers/sirius-vision-critique" "$BIN/sirius-vision-critique"
ln -sfn "$BIN/sirius-harness-modelctl" "$BIN/local-harness-modelctl"
ln -sfn "$BIN/sirius-harness-llama-start" "$BIN/local-harness-llama-start"
ln -sfn "$BIN/sirius-vision-critique" "$BIN/local-harness-vision-critique"
if [ -x "$BIN/local-harness-health" ]; then
  ln -sfn "$BIN/local-harness-health" "$BIN/sirius-harness-health"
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
systemctl --user enable llama-server.service 2>/dev/null || true

echo "Vega setup installed"
echo "  modelctl:  $BIN/sirius-harness-modelctl"
echo "  llama:     $BIN/sirius-harness-llama-start"
echo "  MCP:       $HARNESS/mcp.json"
echo "  plugins:   $CONFIG/plugins"
echo "  skills:    $CONFIG/skills"
