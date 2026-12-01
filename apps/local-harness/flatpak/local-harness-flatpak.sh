#!/bin/sh
set -eu
export HARNESS_UI_DIR=/app/share/local-harness/ui
TOKEN="${HARNESS_TOKEN:-$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')}"
URL="http://127.0.0.1:8787/?token=${TOKEN}"
mkdir -p "$HOME/.config/local-harness"
printf 'PORT=8787\nTOKEN=%s\n' "$TOKEN" > "$HOME/.config/local-harness/flatpak.env"
chmod 600 "$HOME/.config/local-harness/flatpak.env"
(
  i=0
  while [ "$i" -lt 40 ]; do
    if curl -sf http://127.0.0.1:8787/api/health >/dev/null 2>&1; then
      break
    fi
    sleep 0.25
    i=$((i + 1))
  done
  flatpak-spawn --host \
    --env=WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-}" \
    --env=DISPLAY="${DISPLAY:-}" \
    --env=XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-}" \
    --env=DBUS_SESSION_BUS_ADDRESS="unix:path=${XDG_RUNTIME_DIR}/bus" \
    xdg-open "$URL" >/dev/null 2>&1 || true
) &
exec /app/bin/harness --workspace "$HOME" --tool-policy full --allow-web --allow-downloads serve --port 8787 --token "$TOKEN"
