#!/bin/sh
# Builds a tiny Flatpak repo with appstream data, for the helper's real-libflatpak checks.
# Usage: make-repo.sh <out-dir>     (needs flatpak, appstream, appstream-compose, python3)
# Writes <out-dir>/repo and <out-dir>/fixture.flatpakrepo (an unsigned file:// remote).
# Everything here is made up for tests.
set -eu
OUT=${1:?usage: make-repo.sh <out-dir>}
ID=org.pikko.Fixture
ARCH=$(flatpak --default-arch)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
B=$(mktemp -d)
trap 'rm -rf "$B"' EXIT

cat > "$B/metadata" <<META
[Application]
name=$ID
runtime=org.freedesktop.Platform/$ARCH/24.08
sdk=org.freedesktop.Sdk/$ARCH/24.08
command=fixture

[Context]
shared=network;
sockets=x11;
filesystems=home;
META

mkdir -p "$B/files/bin" "$B/files/share/applications" "$B/files/share/metainfo" \
         "$B/files/share/icons/hicolor/128x128/apps"
printf '#!/bin/sh\necho fixture\n' > "$B/files/bin/fixture"
chmod 0755 "$B/files/bin/fixture"
# some payload so the sizes are not zero
python3 -c "import os; open('$B/files/share/payload.bin','wb').write(os.urandom(200000))"

cat > "$B/files/share/applications/$ID.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Plutos Fixture
Comment=A tiny app for tests
Exec=fixture
Icon=$ID
Categories=Utility;
DESK

cat > "$B/files/share/metainfo/$ID.metainfo.xml" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>$ID</id>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>MIT</project_license>
  <name>Plutos Fixture</name>
  <summary>A tiny app for tests</summary>
  <description><p>Only used to test the Flathub source.</p></description>
  <launchable type="desktop-id">$ID.desktop</launchable>
  <categories><category>Utility</category></categories>
  <releases><release version="1.0" date="2026-01-01"/></releases>
</component>
XML

# a real 128 x 128 PNG, written with the standard library
python3 - "$B/files/share/icons/hicolor/128x128/apps/$ID.png" <<'PY'
import struct, sys, zlib
w = h = 128
row = b"\x00" + bytes([255, 138, 102]) * w
raw = row * h
def chunk(t, d):
    c = struct.pack(">I", len(d)) + t + d
    return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) \
      + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
PY

# appstream data for the repo, as flatpak-builder makes it
mkdir -p "$B/files/share/app-info/xmls" "$B/files/share/app-info/icons/flatpak"
appstreamcli compose --prefix=/ --origin=flatpak --components="$ID" \
  --data-dir="$B/files/share/app-info/xmls" --icons-dir="$B/files/share/app-info/icons/flatpak" \
  "$B/files"
for f in "$B"/files/share/app-info/xmls/*.xml.gz; do
  [ "$f" = "$B/files/share/app-info/xmls/$ID.xml.gz" ] || mv "$f" "$B/files/share/app-info/xmls/$ID.xml.gz"
done
flatpak build-finish "$B"
flatpak build-export --disable-sandbox "$OUT/repo" "$B" stable
flatpak build-update-repo "$OUT/repo"

cat > "$OUT/fixture.flatpakrepo" <<REPO
[Flatpak Repo]
Title=Plutos test fixture
Url=file://$OUT/repo
GPGVerify=false
REPO
chmod -R a+rX "$OUT"
echo "fixture repo ready in $OUT"
