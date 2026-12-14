#!/usr/bin/env bash
# The pikko-convert and pikko-os packages (Task 11). Build role, --privileged, root:
#   os/docker/os-run.sh --privileged os/docker/convert-tests/package-test.sh
# Builds both debs (cargo-deb and dpkg-deb), then installs them with the stub packages
# into a clean Ubuntu root (mmdebstrap) and checks, from inside that root, that
# installing is inert, there are no maintainer scripts, polkit knows the action, purge
# keeps the journal and every home file, and the real helper (a test-hooks build, only
# for this round trip) applies and then `pikko-convert --undo` restores the pre-state.
# Everything happens in a throwaway directory tree and a private mount namespace; no
# real disk and nothing of the host's /etc is touched.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
# shellcheck source=/dev/null
SUITE="${SUITE:-$(. /etc/os-release && echo "$VERSION_CODENAME")}"
MIRROR="${MIRROR:-http://archive.ubuntu.com/ubuntu}"
VERSION="9.9.9~pkgtest1"
T="$(mktemp -d /tmp/pikko-pkg.XXXXXX)"
TREE="$T/root"
DEBS="$T/debs"
fail() { echo "FAIL: $*" >&2; exit 1; }
log() { echo "[package-test] $*" >&2; }

cleanup() {
  if grep -q " $T/" /proc/self/mountinfo; then
    echo "WARNING: mounts under $T, not deleting" >&2
    return
  fi
  rm -rf --one-file-system "$T"
}
trap cleanup EXIT

[ "$(id -u)" = 0 ] || fail "needs root (run it with --privileged in the rig)"
[ "$(readlink -f /bin/sh)" = /usr/bin/bash ] || ln -sf /usr/bin/bash /bin/sh # mmdebstrap's fd 16 hook; throwaway container only
mkdir -p "$DEBS"
cd "$REPO"
TARGET="${CARGO_TARGET_DIR:-os/target}"

# ---- build ------------------------------------------------------------------------------
log "cargo deb pikko-convert $VERSION"
cargo deb --manifest-path os/convert/Cargo.toml --deb-version "$VERSION" -o "$DEBS" >&2
log "pikko-os metapackage"
bash os/packaging/pikko-os/build.sh "$VERSION" "$DEBS" >&2
log "stub dependencies at the same version"
STUB_VERSION="$VERSION" bash os/docker/stubs/build-stubs.sh "$DEBS" >&2
mkstub() { # NAME DESCRIPTION: an empty arch-all stub with no scripts
  local d="$T/stub-$1"
  mkdir -p "$d/DEBIAN"
  cat >"$d/DEBIAN/control" <<CTL
Package: $1
Version: $VERSION
Architecture: all
Maintainer: Plutos OS <noreply@invalid.example>
Section: misc
Priority: optional
Description: $2
 Stub for tests only.
CTL
  dpkg-deb --build --root-owner-group "$d" "$DEBS/${1}_${VERSION}_all.deb" >/dev/null
}
mkstub pikko "Plutos (stub)"
mkstub pikko-system "Plutos system (stub)"
log "pikko-convert helper with test hooks (used only for the offline round trip)"
cargo build --quiet --manifest-path os/Cargo.toml -p pikko-convert --features test-hooks \
  --bin pikko-convert-helper

# ---- what the debs say about themselves --------------------------------------------------
CONVERT_DEB="$(ls "$DEBS"/pikko-convert_*.deb)"
OS_DEB="$(ls "$DEBS"/pikko-os_*.deb)"
[ "$(dpkg -I "$OS_DEB" | sed -n 's/^ *Architecture: //p')" = all ] || fail "pikko-os is not Architecture: all"
[ "$(dpkg -I "$CONVERT_DEB" | sed -n 's/^ *Architecture: //p')" = "$(dpkg --print-architecture)" ] ||
  fail "pikko-convert is not built for $(dpkg --print-architecture)"
echo "ok: pikko-os is Architecture: all, pikko-convert is $(dpkg --print-architecture)"

DEPENDS="$(dpkg-deb -f "$OS_DEB" Depends)"
for p in pikko pikko-convert pikko-system pikko-desktop; do
  case "$DEPENDS" in *"$p (= $VERSION)"*) ;; *) fail "pikko-os does not depend on $p (= $VERSION): $DEPENDS" ;; esac
done
for p in pikko-labwc pikko-greeter pikko-branding pikko-apps greetd plymouth "snapper | btrfs-progs"; do
  case "$DEPENDS" in *"$p"*) ;; *) fail "pikko-os does not depend on $p: $DEPENDS" ;; esac
done
[ "$(dpkg-deb -f "$OS_DEB" Recommends)" = unattended-upgrades ] || fail "pikko-os Recommends is not unattended-upgrades"
FILES="$(dpkg-deb -c "$OS_DEB" | grep -vc '^d' || true)"
[ "$FILES" = 1 ] || fail "pikko-os ships $FILES files, wanted only the README"
dpkg-deb -c "$OS_DEB" | grep -q 'usr/share/doc/pikko-os/README' || fail "pikko-os README missing"
for deb in "$OS_DEB" "$CONVERT_DEB"; do
  C="$T/control-$(basename "$deb")"
  dpkg-deb -e "$deb" "$C"
  for s in preinst postinst prerm postrm; do
    [ ! -e "$C/$s" ] || fail "$(basename "$deb") has a $s script"
  done
done
X="$T/convert-files"
dpkg-deb -x "$CONVERT_DEB" "$X"
for f in usr/bin/pikko-convert usr/libexec/pikko/pikko-convert-helper \
  usr/share/polkit-1/actions/org.pikkoos.convert.policy usr/share/applications/pikko-convert.desktop; do
  [ -f "$X/$f" ] || fail "pikko-convert does not ship $f"
done
if grep -q PIKKO_CONVERT_OFFLINE "$X/usr/libexec/pikko/pikko-convert-helper" "$X/usr/bin/pikko-convert"; then
  fail "the shipped programs contain the test hook"
fi
echo "ok: no maintainer scripts, files as listed, no test hook in the shipped helper"

# ---- a clean Ubuntu root -----------------------------------------------------------------
log "mmdebstrap $SUITE minbase"
mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
  --include=systemd,dbus,polkitd,pkexec "$SUITE" "$TREE" "$MIRROR"
mkdir -p "$TREE"/{proc,sys,dev,debs,tmp}
cp "$DEBS"/*.deb "$TREE/debs/"
install -m 755 "$TARGET/debug/pikko-convert-helper" "$TREE/tmp/helper-hooks"
install -m 755 "$HERE/package-inside.sh" "$TREE/tmp/package-inside.sh"
cp /etc/resolv.conf "$TREE/etc/resolv.conf" 2>/dev/null || true

# shellcheck disable=SC2016 # expands inside the namespace shell
unshare --mount --propagation private bash -c '
  set -euo pipefail
  tree="$1"
  mount -t proc proc "$tree/proc"
  mount --rbind /dev "$tree/dev"
  chroot "$tree" env -i HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    DEBIAN_FRONTEND=noninteractive bash /tmp/package-inside.sh
' _ "$TREE" || fail "the checks inside the clean root failed"

echo "PIKKO-OS PACKAGE TEST OK"
