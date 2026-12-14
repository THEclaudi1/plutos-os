#!/bin/sh
# Build pikko-branding_<version>_all.deb with dpkg-deb from a staging tree.
#   build-package.sh <outdir> [version]
# Needs dpkg-deb, gzip, what os/grub/build-theme.sh needs, and node plus
# rsvg-convert (librsvg2-bin) for the boot animation frames.
set -eu
[ $# -ge 1 ] || { echo "usage: build-package.sh <outdir> [version]" >&2; exit 2; }
out=$1; version=${2:-0.1.0}
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
os=$(dirname "$here")
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage/DEBIAN" "$stage/usr/share/plymouth/themes" "$stage/usr/share/grub/themes" \
         "$stage/usr/sbin" "$stage/usr/share/doc/pikko-branding"
cp -r "$os/plymouth/pikko" "$stage/usr/share/plymouth/themes/pikko"
# The boot logo animation frames are made here, from the brand drawing, not committed.
command -v node >/dev/null 2>&1 || { echo "node not found (needed for the boot animation frames)" >&2; exit 1; }
command -v rsvg-convert >/dev/null 2>&1 || { echo "rsvg-convert not found (install librsvg2-bin)" >&2; exit 1; }
node "$os/plymouth/render-frames.mjs" "$stage/usr/share/plymouth/themes/pikko"
sh "$os/grub/build-theme.sh" "$stage/usr/share/grub/themes/pikko"
cp "$here/pikko-boot-theme" "$stage/usr/sbin/pikko-boot-theme"
sed "s/@VERSION@/$version/" "$here/debian/control" > "$stage/DEBIAN/control"
cp "$here/debian/copyright" "$stage/usr/share/doc/pikko-branding/copyright"
sed "s/@VERSION@/$version/" "$here/debian/changelog" | gzip -9n > "$stage/usr/share/doc/pikko-branding/changelog.gz"

find "$stage" -type d -exec chmod 755 {} +
find "$stage" -type f -exec chmod 644 {} +
chmod 755 "$stage/usr/sbin/pikko-boot-theme"
size=$(du -sk "$stage/usr" | cut -f1)
echo "Installed-Size: $size" >> "$stage/DEBIAN/control"

mkdir -p "$out"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$out/pikko-branding_${version}_all.deb"
