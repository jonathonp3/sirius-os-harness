#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin/harness-desktop"
SHARE="$PREFIX/share/harness-desktop"
UNIT="$HOME/.config/systemd/user/harness-desktop.service"
mkdir -p "$PREFIX/bin" "$SHARE/ui" "$HOME/.config/harness-desktop" "$(dirname "$UNIT")"
install -m755 "${HARNESS_DESKTOP_BIN:-$ROOT/../../target/release/harness-desktop}" "$BIN"
ln -sfn "$BIN" "$PREFIX/bin/harness"
rm -rf "$SHARE/ui"; cp -a "$ROOT/ui/dist" "$SHARE/ui"
install -m644 "$ROOT/config/models.json" "$SHARE/models.json"
if [ ! -f "$HOME/.config/harness-desktop/mcp.json" ]; then
  printf '{"servers":[]}\n' > "$HOME/.config/harness-desktop/mcp.json"
fi
install -m755 "$ROOT/packaging/harness-desktop-open.sh" "$PREFIX/bin/harness-desktop-open"
mkdir -p "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/256x256/apps"
sed "s|@HOME@|$HOME|g" "$ROOT/packaging/harness-desktop.desktop" > "$HOME/.local/share/applications/harness-desktop.desktop"
chmod 644 "$HOME/.local/share/applications/harness-desktop.desktop"
install -m644 "$ROOT/ui/src/assets/altair-icon.png" "$HOME/.local/share/icons/hicolor/256x256/apps/harness-desktop.png"
install -m644 "$ROOT/packaging/harness-desktop.service" "$UNIT"
systemctl --user daemon-reload
systemctl --user enable --now harness-desktop.service
echo "Installed Harness desktop host service:"
echo "  binary: $BIN"
echo "  ui:     $SHARE/ui"
echo "  unit:   $UNIT"
