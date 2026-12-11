#!/bin/bash
# Install the shared llama.cpp model service that Lyra talks to.
#
# Lyra is a client: it expects llama-server on 127.0.0.1:8080 and has no way to
# install or select a model itself. On a machine where only Lyra is installed
# there is nothing behind that port, so this script installs the service the
# same way Vega does, from the same helper scripts.
#
# The helpers are not copied into this repository. They are bundled from
# apps/vega-gtk/assets/helpers at build time, so there is one copy to maintain
# and the two apps cannot drift apart.
set -euo pipefail

SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Locate the helpers in each context this script runs from: inside the AppImage
# (resources/helpers), beside the script, a source checkout, or one of the
# Flatpak layouts, where the payload sits under /app rather than next to it.
# SIRIUS_APP_ROOT prefixes the /app locations so the Flatpak layout can be
# exercised outside a sandbox; it is empty in every real install.
APP_ROOT="${SIRIUS_APP_ROOT:-}"
HELPERS=""
for candidate in \
  "$SELF_DIR/../resources/helpers" \
  "$SELF_DIR/helpers" \
  "$SELF_DIR/../../vega-gtk/assets/helpers" \
  "$APP_ROOT/app/lyra/resources/helpers" \
  "$APP_ROOT/app/share/lyra/helpers" \
  "$APP_ROOT/app/share/vega/assets/helpers"
do
  if [ -d "$candidate" ]; then
    HELPERS="$(cd "$candidate" && pwd)"
    break
  fi
done
if [ -z "$HELPERS" ]; then
  echo "setup-assets: cannot find the helper scripts." >&2
  echo "  looked beside $SELF_DIR and under /app" >&2
  exit 1
fi

HOME="${HOME:?HOME is not set}"
BIN="$HOME/.local/bin"
# The model service keeps its own config. Lyra's app config lives in
# ~/.config/lyra, but the selected model is shared with every other client.
CONFIG="$HOME/.config/sirius-harness"
LEGACY_CONFIG="$HOME/.config/local-harness"
UNIT="$HOME/.config/systemd/user"

if [ ! -e "$CONFIG" ] && [ -d "$LEGACY_CONFIG" ]; then
  cp -a "$LEGACY_CONFIG" "$CONFIG"
fi
mkdir -p "$BIN" "$CONFIG" "$UNIT"

install -Dm755 "$HELPERS/sirius-harness-modelctl" "$BIN/sirius-harness-modelctl"
install -Dm755 "$HELPERS/sirius-harness-llama-start" "$BIN/sirius-harness-llama-start"
if [ -f "$HELPERS/sirius-vision-critique" ]; then
  install -Dm755 "$HELPERS/sirius-vision-critique" "$BIN/sirius-vision-critique"
  ln -sfn "$BIN/sirius-vision-critique" "$BIN/local-harness-vision-critique"
fi
ln -sfn "$BIN/sirius-harness-modelctl" "$BIN/local-harness-modelctl"
ln -sfn "$BIN/sirius-harness-llama-start" "$BIN/local-harness-llama-start"

if [ ! -f "$UNIT/llama-server.service" ]; then
  install -Dm644 "$HELPERS/llama-server.service" "$UNIT/llama-server.service"
fi
# Kept separate from the unit so a local edit survives an upgrade, and so the
# context window stays in step with the prompt budget the clients read back.
if [ ! -f "$UNIT/llama-server.service.d/20-ctx.conf" ]; then
  install -Dm644 "$HELPERS/llama-server.service.d/20-ctx.conf" "$UNIT/llama-server.service.d/20-ctx.conf"
fi
systemctl --user daemon-reload 2>/dev/null || true
systemctl --user enable llama-server.service 2>/dev/null || true

echo "Lyra model service installed"
echo "  modelctl:  $BIN/sirius-harness-modelctl"
echo "  llama:     $BIN/sirius-harness-llama-start"
echo "  config:    $CONFIG/selected-model.json"
echo
echo "Next: install and select a model, then start the service."
echo "  $BIN/sirius-harness-modelctl list"
echo "  $BIN/sirius-harness-modelctl install <owner/repo> <model.gguf>"
echo "  systemctl --user restart llama-server"
