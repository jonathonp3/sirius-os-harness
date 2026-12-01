#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=$(ls release/Altair-*.AppImage | head -1)
[ -n "$OUT" ] || { echo "AppImage not found" >&2; exit 1; }
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
cd "$TMP"
APPIMAGE_EXTRACT_AND_RUN=1 "$OLDPWD/$OUT" --appimage-extract >/dev/null
APPDIR="$TMP/squashfs-root"
install -Dm644 "$OLDPWD/build/org.siriusos.Altair.metainfo.xml" "$APPDIR/usr/share/metainfo/org.siriusos.Altair.metainfo.xml"

# Electron must not inherit ELECTRON_RUN_AS_NODE. The desktop entry asks the
# AppImage runtime to extract-and-run, which works without FUSE.
python3 - "$APPDIR" <<'PY'
from pathlib import Path
import sys
app = Path(sys.argv[1])
apprun = app / "AppRun"
text = apprun.read_text()
if "unset ELECTRON_RUN_AS_NODE" not in text:
    text = text.replace("set -e\n", "set -e\nunset ELECTRON_RUN_AS_NODE\n", 1)
    apprun.write_text(text)
for desktop in app.glob("*.desktop"):
    body = desktop.read_text().replace("Exec=AppRun", "Exec=env APPIMAGE_EXTRACT_AND_RUN=1 AppRun")
    desktop.write_text(body)
PY
chmod -R a+rX "$APPDIR"

TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ] || [ ! -x "$TOOL" ]; then
  TOOL="$TMP/appimagetool"
  curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi
UPDATE_INFO="gh-releases-zsync|jonathonp3|sirius-os-harness|latest-desktop|Altair-*.AppImage.zsync"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -u "$UPDATE_INFO" "$APPDIR" "$OLDPWD/$OUT"

if command -v zsyncmake >/dev/null 2>&1; then
  (cd "$OLDPWD" && zsyncmake -u "https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-desktop/Altair-*.AppImage" -o "$OUT.zsync" "$OUT")
fi
echo "packaged $OUT with update information"
