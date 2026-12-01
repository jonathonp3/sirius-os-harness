#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=$(ls release/Altair-*.AppImage | head -1)
[ -n "$OUT" ] || { echo "AppImage not found" >&2; exit 1; }
SOURCE="$PWD/$OUT"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

cd "$TMP"
APPIMAGE_EXTRACT_AND_RUN=1 "$SOURCE" --appimage-extract >/dev/null
APPDIR="$TMP/squashfs-root"
install -Dm644 "$OLDPWD/build/org.siriusos.Altair.metainfo.xml" "$APPDIR/usr/share/metainfo/org.siriusos.Altair.metainfo.xml"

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
python3 - "$TOOL" "$TMP/runtime" <<'PY'
from pathlib import Path
import sys
data = Path(sys.argv[1]).read_bytes()
offset = data.find(b"hsqs")
if offset <= 0:
    raise SystemExit("could not locate appimagetool runtime")
Path(sys.argv[2]).write_bytes(data[:offset])
PY
UPDATE_INFO="gh-releases-zsync|jonathonp3|sirius-os-harness|latest-desktop|Altair-*.AppImage.zsync"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --runtime-file "$TMP/runtime" -u "$UPDATE_INFO" "$APPDIR" "$SOURCE"

if command -v zsyncmake >/dev/null 2>&1; then
  (cd "$(dirname "$SOURCE")" && zsyncmake -u "https://github.com/jonathonp3/sirius-os-harness/releases/download/latest-desktop/Altair-*.AppImage" -o "$(basename "$OUT").zsync" "$(basename "$OUT")")
fi
echo "packaged $OUT with update information"
