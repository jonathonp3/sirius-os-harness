#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${VERSION:-$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml)}"
OUT="${OUT:-$PWD/VegaGtk-${VERSION}.AppImage}"
BIN="${BIN:-$PWD/../../target/release/vega-gtk}"
PACKAGING="$PWD/packaging"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

[ -x "$BIN" ] || { echo "missing binary: $BIN" >&2; exit 1; }
[ -f "$PACKAGING/org.jonathonp3.Vega.Gtk.desktop" ] || { echo "missing desktop file" >&2; exit 1; }
[ -f "$PACKAGING/org.jonathonp3.Vega.Gtk.png" ] || { echo "missing icon" >&2; exit 1; }
[ -f "$PACKAGING/org.jonathonp3.Vega.Gtk.metainfo.xml" ] || { echo "missing metainfo" >&2; exit 1; }

APPDIR="$WORK/AppDir"
mkdir -p "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/metainfo"

install -Dm755 "$BIN" "$APPDIR/usr/bin/vega-gtk"
install -Dm644 "$PACKAGING/org.jonathonp3.Vega.Gtk.desktop" "$APPDIR/usr/share/applications/org.jonathonp3.Vega.Gtk.desktop"
printf '\nX-AppImage-Version=%s\n' "$VERSION" >> "$APPDIR/usr/share/applications/org.jonathonp3.Vega.Gtk.desktop"
install -Dm644 "$PACKAGING/org.jonathonp3.Vega.Gtk.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/org.jonathonp3.Vega.Gtk.png"
install -Dm644 "$PACKAGING/org.jonathonp3.Vega.Gtk.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/vega-gtk.png"
install -Dm644 "$PACKAGING/org.jonathonp3.Vega.Gtk.metainfo.xml" "$APPDIR/usr/share/metainfo/org.jonathonp3.Vega.Gtk.metainfo.xml"
install -Dm644 "$PACKAGING/org.jonathonp3.Vega.Gtk.metainfo.xml" "$APPDIR/usr/share/metainfo/org.jonathonp3.Vega.Gtk.appdata.xml"

cp "$APPDIR/usr/share/applications/org.jonathonp3.Vega.Gtk.desktop" "$APPDIR/"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/org.jonathonp3.Vega.Gtk.png" "$APPDIR/"
ln -sf org.jonathonp3.Vega.Gtk.png "$APPDIR/.DirIcon"
cp "$APPDIR/usr/share/metainfo/org.jonathonp3.Vega.Gtk.appdata.xml" "$APPDIR/"
install -d "$APPDIR/usr/share/vega"
cp -a "$PWD/assets" "$APPDIR/usr/share/vega/assets"
for helper in "$PWD/../../target/release/sirius-runner"; do
  [ -x "$helper" ] || continue
  install -Dm755 "$helper" "$APPDIR/usr/share/vega/assets/helpers/$(basename "$helper")"
done
install -Dm755 "$PWD/packaging/setup-assets.sh" "$APPDIR/usr/share/vega/setup-assets.sh"

mkdir -p "$APPDIR/usr/lib"
for name in libspelling-1.so libicuuc.so libicui18n.so libicudata.so; do
  # `awk ... exit` closes the pipe early, which makes ldconfig die of SIGPIPE.
  # Under `set -o pipefail` that aborts the whole build, so read the full list
  # and pick the first match in awk without an early exit.
  lib=$(ldconfig -p 2>/dev/null | awk -v n="$name" '$1 ~ ("^" n "[.0-9]*$") && !found {print $NF; found=1}')
  [ -n "$lib" ] && [ -f "$lib" ] && install -Dm755 "$lib" "$APPDIR/usr/lib/$(basename "$lib")"
done

# Bundle hunspell dictionaries. libspelling loads these through enchant at
# runtime; without them the spell checker silently has no language and the
# right-click menu shows no suggestions. They are small (~1 MB for three
# locales) and bundling makes spelling independent of the host.
SPELL_DIR="$APPDIR/usr/share/hunspell"
mkdir -p "$SPELL_DIR"
for locale in en_US en_GB en_AU; do
  for ext in aff dic; do
    src="/usr/share/hunspell/${locale}.${ext}"
    if [ -f "$src" ]; then
      install -Dm644 "$src" "$SPELL_DIR/${locale}.${ext}"
    else
      echo "warning: missing dictionary $src" >&2
    fi
  done
done
if [ -z "$(ls -A "$SPELL_DIR" 2>/dev/null)" ]; then
  echo "error: no hunspell dictionaries found; spell check would be broken" >&2
  exit 1
fi

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
export GSK_RENDERER="${GSK_RENDERER:-cairo}"
export LD_LIBRARY_PATH="$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
# Put the bundled hunspell dictionaries on the data path so libspelling finds
# them regardless of what the host has installed.
export XDG_DATA_DIRS="$APPDIR/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$APPDIR/usr/bin/vega-gtk" "$@"
EOF
chmod +x "$APPDIR/AppRun"
chmod -R a+rX "$APPDIR"

TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ] || [ ! -x "$TOOL" ]; then
  TOOL="$WORK/appimagetool"
  curl -fsSL -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi

UPDATE_INFO="gh-releases-zsync|jonathonp3|sirius-os-harness|latest|VegaGtk-*.AppImage.zsync"
cd "$WORK"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -n -u "$UPDATE_INFO" "$APPDIR" "$OUT"
ZSYNC="$WORK/$(basename "$OUT").zsync"
if [ -f "$ZSYNC" ]; then
  cp "$ZSYNC" "$OUT.zsync"
elif [ -f "$OUT.zsync" ]; then
  :
elif command -v zsyncmake >/dev/null 2>&1; then
  zsyncmake -u "$OUT" -o "$OUT.zsync"
fi
echo "built $OUT"
[ -f "$OUT.zsync" ] && echo "built $OUT.zsync" || echo "warning: zsyncmake unavailable; .zsync not generated"
