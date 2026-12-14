#!/usr/bin/env bash
# Crash safety of the conversion executor (Task 9). Build role, --privileged, root.
#
# A throwaway root (mmdebstrap minbase) holds fake gdm and greetd units that each declare
# Alias=display-manager.service, fake session files and the stub pikko-branding with its
# test-double pikko-boot-theme. There is no systemd as PID 1 here, so everything uses the
# offline forms: `systemctl --root=DIR enable|disable` (real symlinks), `dpkg-divert
# --admindir/--instdir` (real), and update-alternatives as run by the test double in a chroot.
# Only this directory is touched: never a real disk, never the host's /etc.
#
# For every step index n: apply with PIKKO_CONVERT_FAIL_AT=n (the process dies with 137
# before step n is marked Done), then undo, and compare a tree hash with the pre-state.
# Each run is in its own mount namespace, so the /proc /sys /dev binds a killed process
# leaves behind disappear with it and can never survive into a cleanup.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
# shellcheck source=/dev/null
SUITE="${SUITE:-$(. /etc/os-release && echo "$VERSION_CODENAME")}"
MIRROR="${MIRROR:-http://archive.ubuntu.com/ubuntu}"
T="$(mktemp -d /tmp/pikko-crash.XXXXXX)"
TREE="$T/root"
BIN="$T/bin"
fail() { echo "FAIL: $*" >&2; exit 1; }
log() { echo "[t_crash] $*" >&2; }

cleanup() {
  # Mounts belong to throwaway namespaces; if one is somehow visible here, refuse to delete.
  if grep -q " $T/" /proc/self/mountinfo; then
    echo "WARNING: mounts under $T, not deleting" >&2
    return
  fi
  rm -rf --one-file-system "$T"
}
trap cleanup EXIT

[ "$(id -u)" = 0 ] || fail "needs root (run it with --privileged in the rig)"
command -v systemctl >/dev/null || fail "no systemctl in the rig"
[ "$(readlink -f /bin/sh)" = /usr/bin/bash ] || ln -sf /usr/bin/bash /bin/sh # mmdebstrap's fd 16 hook; throwaway container only

mkdir -p "$BIN"
cd "$REPO"
log "build pikko-image-steps (no test features) and the crash harness (fault-injection)"
cargo build --quiet --manifest-path os/Cargo.toml -p pikko-os-core --bin pikko-image-steps
cp "${CARGO_TARGET_DIR:-os/target}/debug/pikko-image-steps" "$BIN/"
cargo build --quiet --manifest-path os/Cargo.toml -p pikko-os-core --features fault-injection \
  --example convert-crash-harness
cp "${CARGO_TARGET_DIR:-os/target}/debug/examples/convert-crash-harness" "$BIN/"

log "mmdebstrap $SUITE minbase"
mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main "$SUITE" "$TREE" "$MIRROR"
mkdir -p "$TREE"/{proc,sys,dev}

log "stub pikko-branding (test-double pikko-boot-theme)"
"$REPO/os/docker/stubs/build-stubs.sh" "$T/stubs" >/dev/null
dpkg-deb -x "$T"/stubs/pikko-branding_*.deb "$TREE"
[ -x "$TREE/usr/sbin/pikko-boot-theme" ] || fail "test double missing from the tree"

log "fake units and session files"
mkdir -p "$TREE/usr/lib/systemd/system" "$TREE/etc/X11" \
  "$TREE/usr/share/wayland-sessions" "$TREE/usr/share/xsessions"
for u in gdm greetd; do
  cat >"$TREE/usr/lib/systemd/system/$u.service" <<UNIT
[Unit]
Description=Fake $u (test only)

[Service]
ExecStart=/bin/true

[Install]
Alias=display-manager.service
WantedBy=graphical.target
UNIT
done
echo /usr/sbin/gdm3 >"$TREE/etc/X11/default-display-manager"
for f in wayland-sessions/ubuntu wayland-sessions/gnome xsessions/ubuntu xsessions/gnome-xorg; do
  printf '[Desktop Entry]\nName=Fake session\nExec=/bin/true\nType=Application\n' \
    >"$TREE/usr/share/$f.desktop"
done
systemctl --root="$TREE" enable gdm.service >/dev/null 2>&1

run_in_ns() { unshare --mount --propagation private "$@"; }
tree_hash() {
  (
    cd "$TREE"
    for d in etc/systemd usr/share/wayland-sessions usr/share/xsessions etc/alternatives \
      etc/default/grub.d var/lib/dpkg/alternatives; do
      [ -e "$d" ] && find "$d" \( -type f -o -type l \) -print0
    done | sort -z | while IFS= read -r -d '' f; do
      if [ -L "$f" ]; then
        printf 'L %s -> %s\n' "$f" "$(readlink "$f")"
      else
        printf 'F %s %s %s\n' "$f" "$(stat -c %a "$f")" "$(sha256sum <"$f" | cut -d' ' -f1)"
      fi
    done
    dpkg-divert --admindir "$TREE/var/lib/dpkg" --list
  ) | sha256sum | cut -d' ' -f1
}
dm_target() { # basename of the display-manager alias target, or "none"
  local l="$TREE/etc/systemd/system/display-manager.service"
  if [ -L "$l" ]; then basename "$(readlink "$l")"; else echo none; fi
}
JOURNAL="$TREE/var/lib/pikko/conversion.json"
no_mounts() { ! grep -q " $TREE/" /proc/self/mountinfo || fail "a bind mount leaked into the host namespace"; }

PRE="$(tree_hash)"
[ "$(dm_target)" = gdm.service ] || fail "pre-state: display manager is $(dm_target)"
log "pre-state hash $PRE"

crashes=0
for n in $(seq 0 20); do
  rc=0
  PIKKO_CONVERT_FAIL_AT="$n" run_in_ns "$BIN/convert-crash-harness" apply "$TREE" 2>"$T/apply.log" || rc=$?
  no_mounts
  if [ "$rc" = 0 ]; then
    # Past the last step: a whole, uninterrupted apply.
    [ "$(dm_target)" = greetd.service ] || fail "applied: display manager is $(dm_target)"
    grep -q '"state": "Applied"' "$JOURNAL" || fail "applied: journal is not Applied"
    [ -e "$TREE/usr/share/wayland-sessions/ubuntu.desktop.pikko-diverted" ] || fail "applied: no divert"
    [ ! -e "$TREE/usr/share/wayland-sessions/ubuntu.desktop" ] || fail "applied: session still offered"
    [ -e "$TREE/etc/default/grub.d/90-pikko.cfg" ] || fail "applied: boot theme not enabled"
    [ "$(tree_hash)" != "$PRE" ] || fail "applied: nothing changed"
    log "step count $n: full apply ok"
  else
    [ "$rc" = 137 ] || { cat "$T/apply.log" >&2; fail "apply at step $n exited $rc, wanted 137"; }
    crashes=$((crashes + 1))
    # Neither display manager may be missing without the journal showing the open window.
    if [ "$(dm_target)" = none ]; then
      grep -q '"Intent"' "$JOURNAL" || fail "crash at $n: no display manager and no Intent in the journal"
    fi
    grep -q '"Intent"' "$JOURNAL" || fail "crash at $n: no Intent entry in the journal"
  fi

  run_in_ns "$BIN/convert-crash-harness" undo "$TREE" 2>"$T/undo.log" || { cat "$T/undo.log" >&2; fail "undo after step $n failed"; }
  no_mounts
  [ "$(tree_hash)" = "$PRE" ] || fail "crash at $n then undo: tree differs from the pre-state"
  [ "$(dm_target)" = gdm.service ] || fail "after undo at $n: display manager is $(dm_target)"
  grep -q '"state": "Undone"' "$JOURNAL" || fail "after undo at $n: journal is not Undone"
  if grep -q '"Done"\|"Intent"' "$JOURNAL"; then fail "after undo at $n: journal still has live entries"; fi
  # Idempotent: a second undo changes nothing.
  run_in_ns "$BIN/convert-crash-harness" undo "$TREE" 2>/dev/null || fail "second undo at $n failed"
  [ "$(tree_hash)" = "$PRE" ] || fail "second undo at $n changed the tree"
  [ "$rc" = 0 ] && break
done
[ "$crashes" = 7 ] || fail "expected 7 crash points (7 steps), saw $crashes"
echo "crash_at_every_step_then_undo_restores_state: ok ($crashes crash points)"

# The image-only entry point on a tree without GDM, the way the image build uses it.
log "pikko-image-steps"
systemctl --root="$TREE" disable gdm.service >/dev/null 2>&1
rc=0
"$BIN/pikko-image-steps" apply --root / 2>/dev/null || rc=$?
[ "$rc" = 2 ] || fail "pikko-image-steps accepted / (exit $rc)"
rc=0
"$BIN/pikko-image-steps" apply --root "$TREE" extra 2>/dev/null || rc=$?
[ "$rc" = 2 ] || fail "pikko-image-steps accepted an extra argument (exit $rc)"
run_in_ns "$BIN/pikko-image-steps" apply --root "$TREE" || fail "pikko-image-steps apply failed"
no_mounts
[ "$(dm_target)" = greetd.service ] || fail "image: display manager is $(dm_target)"
[ "$(chroot "$TREE" /usr/sbin/pikko-boot-theme status)" = enabled ] || fail "image: boot theme not enabled"
grep -q '"profile": "Image"' "$JOURNAL" || fail "image: journal profile"
[ ! -e "$TREE/usr/share/wayland-sessions/ubuntu.desktop.pikko-diverted" ] || fail "image: sessions diverted"

echo "CONVERT CRASH TESTS OK"
