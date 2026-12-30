#!/usr/bin/env bash
# Build an offline-buildable Altair SRPM from the harness workspace.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${OUT:-$REPO_ROOT/dist}"
PACKAGE="sirius-os-altair"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$REPO_ROOT/apps/altair/Cargo.toml" | head -1)"

if [ -z "$VERSION" ]; then
  echo "error: could not read version from apps/altair/Cargo.toml" >&2
  exit 1
fi
echo "==> version: $VERSION"

rpmdev-setuptree 2>/dev/null || mkdir -p ~/rpmbuild/{SOURCES,SPECS,RPMS,SRPMS,BUILD,BUILDROOT}

SOURCE_TAR="$HOME/rpmbuild/SOURCES/${PACKAGE}-${VERSION}.tar.gz"
SOURCE_DIR="$(mktemp -d)"
VENDOR_DIR="$(mktemp -d)"
trap 'rm -rf "$SOURCE_DIR" "$VENDOR_DIR"' EXIT

echo "==> source tarball"
SOURCE_TOP="$SOURCE_DIR/${PACKAGE}-${VERSION}"
mkdir -p "$SOURCE_TOP"
tar -C "$REPO_ROOT" \
  --exclude='./.git' --exclude='./target' --exclude='./apps/*/target' \
  --exclude='./dist' --exclude='./apps/*/desktop/release' \
  --exclude='./node_modules' --exclude='*/node_modules' --exclude='./.pnpm-store' \
  --exclude='./benchmarks' --exclude='*.AppImage' --exclude='*.AppImage.zsync' \
  --exclude='*.local.md' \
  -cf - . | tar -C "$SOURCE_TOP" -xf -
tar -C "$SOURCE_DIR" -czf "$SOURCE_TAR" "${PACKAGE}-${VERSION}"
ls -lh "$SOURCE_TAR"

echo "==> vendor tarball"
(
  cd "$REPO_ROOT"
  cargo vendor --locked "$VENDOR_DIR/vendor" >/dev/null
)
VENDOR_TAR="$HOME/rpmbuild/SOURCES/${PACKAGE}-${VERSION}-vendor.tar.xz"
tar -C "$VENDOR_DIR" -cJf "$VENDOR_TAR" vendor
ls -lh "$VENDOR_TAR"

echo "==> template spec"
SPEC_SRC="$REPO_ROOT/rpm/${PACKAGE}.spec"
SPEC_DST="$HOME/rpmbuild/SPECS/${PACKAGE}.spec"
sed "s|@ALTAIR_VERSION@|${VERSION}|g" "$SPEC_SRC" > "$SPEC_DST"
if grep -q '@ALTAIR_VERSION@' "$SPEC_DST"; then
  echo "error: @ALTAIR_VERSION@ placeholder still present in generated spec" >&2
  exit 1
fi

echo "==> rpmbuild -bs"
MARKER="$HOME/rpmbuild/SRPMS/.last-build-$$"
touch "$MARKER"
cd "$HOME/rpmbuild/SPECS"
rpmbuild -bs "$SPEC_DST"

echo "==> copy SRPM to $OUT"
mkdir -p "$OUT"
found=0
while IFS= read -r srpm; do
  cp -v "$srpm" "$OUT/"
  found=$((found + 1))
done < <(find "$HOME/rpmbuild/SRPMS" -maxdepth 1 -name "${PACKAGE}-*.src.rpm" -newer "$MARKER")
rm -f "$MARKER"

if [ "$found" -eq 0 ]; then
  echo "error: rpmbuild -bs did not produce a new .src.rpm" >&2
  exit 1
fi
ls -lh "$OUT"/"${PACKAGE}"-*.src.rpm
