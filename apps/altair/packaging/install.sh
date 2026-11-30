#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin/altair"
SHARE="$PREFIX/share/altair"
UNIT="$HOME/.config/systemd/user/altair.service"
mkdir -p "$PREFIX/bin" "$SHARE/ui" "$HOME/.config/altair" "$(dirname "$UNIT")"
install -m755 "${ALTAIR_BIN:-$ROOT/../../target/release/altair}" "$BIN"
rm -rf "$SHARE/ui"; cp -a "$ROOT/ui/dist" "$SHARE/ui"
install -m644 "$ROOT/config/models.json" "$SHARE/models.json"
if [ ! -f "$HOME/.config/altair/mcp.json" ]; then
  printf '{"servers":[]}\n' > "$HOME/.config/altair/mcp.json"
fi
install -m644 "$ROOT/packaging/altair.service" "$UNIT"
systemctl --user daemon-reload
systemctl --user enable --now altair.service
echo "Installed Altair:"
echo "  binary: $BIN"
echo "  ui:     $SHARE/ui"
echo "  unit:   $UNIT"
