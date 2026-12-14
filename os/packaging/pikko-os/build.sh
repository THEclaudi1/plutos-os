#!/usr/bin/env bash
# Builds the arch-all metapackage with dpkg-deb. @VERSION@ comes from the release tag
# (R6): an arch-all package cannot use ${binary:Version} for arch-specific dependencies.
#   os/packaging/pikko-os/build.sh VERSION OUTDIR   -> OUTDIR/pikko-os_VERSION_all.deb
set -euo pipefail
[ "$#" -eq 2 ] || { echo "usage: build.sh VERSION OUTDIR" >&2; exit 2; }
VERSION="$1"
OUT="$2"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
case "$VERSION" in
  *[!A-Za-z0-9.+~-]* | "") echo "build.sh: bad version: $VERSION" >&2; exit 2 ;;
esac
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/pkg/DEBIAN" "$T/pkg/usr/share/doc/pikko-os"
sed "s/@VERSION@/$VERSION/g" "$HERE/control.in" >"$T/pkg/DEBIAN/control"
install -m 644 "$HERE/README" "$T/pkg/usr/share/doc/pikko-os/README"
find "$T/pkg" -type d -exec chmod 755 {} +
deb="$OUT/pikko-os_${VERSION}_all.deb"
# GNU tar under amd64 emulation on an Apple-silicon host cannot create or stat nested
# paths; true only there, never on a native build machine.
tar_is_broken() {
  local d rc=0
  d="$(mktemp -d)"
  { mkdir -p "$d/x/y" && tar -cf "$d/x.tar" -C "$d" x && mkdir "$d/z" && tar -C "$d/z" -xf "$d/x.tar"; } 2>/dev/null || rc=$?
  rm -rf "$d"
  [ "$rc" != 0 ]
}
if ! dpkg-deb --build --root-owner-group "$T/pkg" "$deb" >/dev/null 2>"$T/err"; then
  tar_is_broken || { cat "$T/err" >&2; exit 1; }
  # Only under that emulation: assemble the same deb by hand.
  rm -f "$deb"
  mkdir -p "$T/ar"
  printf '2.0\n' >"$T/ar/debian-binary"
  tar -C "$T/pkg/DEBIAN" --owner=0 --group=0 --numeric-owner -czf "$T/ar/control.tar.gz" .
  tar -C "$T/pkg" --exclude=./DEBIAN --owner=0 --group=0 --numeric-owner -czf "$T/ar/data.tar.gz" .
  (cd "$T/ar" && ar rc "$deb" debian-binary control.tar.gz data.tar.gz)
  dpkg-deb -I "$deb" >/dev/null || { cat "$T/err" >&2; exit 1; }
fi
echo "built $OUT/pikko-os_${VERSION}_all.deb"
