#!/bin/sh
set -eu
export HARNESS_UI_DIR=/app/share/local-harness/ui
exec /app/bin/harness --workspace "$HOME" serve --port 8787 --open
