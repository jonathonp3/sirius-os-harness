#!/usr/bin/env bash
set -euo pipefail
if ! systemctl --user is-active --quiet harness-desktop.service; then
  systemctl --user start harness-desktop.service
fi
for _ in $(seq 1 40); do
  curl -sf http://127.0.0.1:8791/api/health >/dev/null && break
  sleep 0.25
done
TOKEN=$(journalctl --user -u harness-desktop.service --no-pager 2>/dev/null | grep -o 'token=[0-9a-f]*' | tail -1 | cut -d= -f2)
URL="http://127.0.0.1:8791/?token=${TOKEN}"
if [ "${HARNESS_DESKTOP_OPEN_DRY_RUN:-}" = "1" ]; then
  echo "$URL"
else
  xdg-open "$URL" >/dev/null 2>&1 &
fi
