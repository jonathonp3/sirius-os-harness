#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=$(ls -t release/Deneb-*.AppImage | head -1)
[ -n "$OUT" ] || { echo "AppImage not found" >&2; exit 1; }
SOURCE="$PWD/$OUT"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
cd "$TMP"
APPIMAGE_EXTRACT_AND_RUN=1 "$SOURCE" --appimage-extract >/dev/null
APPDIR="$TMP/squashfs-root"
install -Dm644 "$OLDPWD/../flatpak-native/org.siriusos.Deneb.Electron.metainfo.xml" "$APPDIR/usr/share/metainfo/org.siriusos.Deneb.Electron.metainfo.xml"
install -Dm644 "$OLDPWD/../flatpak-native/org.siriusos.Deneb.Electron.metainfo.xml" "$APPDIR/usr/share/metainfo/deneb-electron.appdata.xml"

python3 - "$APPDIR" <<'PY'
from pathlib import Path
import sys
app = Path(sys.argv[1])
apprun = app / "AppRun"
text = apprun.read_text()
if "unset ELECTRON_RUN_AS_NODE" not in text:
    apprun.write_text(text.replace("set -e\n", "set -e\nunset ELECTRON_RUN_AS_NODE\n", 1))
for desktop in app.glob("*.desktop"):
    desktop.write_text(desktop.read_text().replace("Exec=AppRun", "Exec=env APPIMAGE_EXTRACT_AND_RUN=1 AppRun"))
PY
chmod -R a+rX "$APPDIR"

TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ] || [ ! -x "$TOOL" ]; then
  TOOL="$TMP/appimagetool"
  curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi
UPDATE_INFO="gh-releases-zsync|jonathonp3|sirius-os-harness|latest-deneb-electron|Deneb-*.AppImage.zsync"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -n -u "$UPDATE_INFO" "$APPDIR" "$SOURCE"

# appimagetool writes the zsync next to its working directory when zsyncmake exists.
if [ -f "$TMP/${OUT##*/}.zsync" ]; then
  cp "$TMP/${OUT##*/}.zsync" "$OLDPWD/${OUT}.zsync"
fi
echo "packaged $OUT with AppStream and update information"
