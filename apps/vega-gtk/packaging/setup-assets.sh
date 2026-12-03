#!/bin/bash
# Install Vega's model helpers, MCP examples, plugins, and skills for the current user.
set -euo pipefail
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -d "$SELF_DIR/assets" ]; then ASSETS="$SELF_DIR/assets"; else ASSETS="$SELF_DIR/../assets"; fi
HOME="${HOME:?HOME is not set}"
BIN="$HOME/.local/bin"
HARNESS="$HOME/.harness"
CONFIG="$HOME/.config/local-harness"
UNIT="$HOME/.config/systemd/user"

install -Dm755 "$ASSETS/helpers/local-harness-modelctl" "$BIN/local-harness-modelctl"
install -Dm755 "$ASSETS/helpers/local-harness-llama-start" "$BIN/local-harness-llama-start"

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
systemctl --user daemon-reload 2>/dev/null || true
systemctl --user enable llama-server.service 2>/dev/null || true

echo "Vega setup installed"
echo "  modelctl:  $BIN/local-harness-modelctl"
echo "  llama:     $BIN/local-harness-llama-start"
echo "  MCP:       $HARNESS/mcp.json"
echo "  plugins:   $CONFIG/plugins"
echo "  skills:    $CONFIG/skills"
