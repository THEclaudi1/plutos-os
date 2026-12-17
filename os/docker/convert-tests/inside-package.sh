#!/usr/bin/env bash
# Runs INSIDE the pikko-ubuntu-desktop container (see t_package_desktop.sh). Root, throwaway.
set -euo pipefail

fail() { echo "FAIL: $*" >&2; exit 1; }
log() { echo "[t_package_desktop] $*" >&2; }
HELPER=/usr/libexec/pikko/pikko-convert-helper

[ -f /etc/pikko-test-container ] || fail "not in the pikko-ubuntu-desktop container"
[ "$(id -u)" = 0 ] || fail "needs root"
install -D -m 755 /bin-under-test/pikko-convert-helper "$HELPER"
install -m 755 /bin-under-test/pikko-convert /usr/bin/pikko-convert

mkdir -p /tmp/shim
printf '#!/bin/sh\necho called >/tmp/pkexec-called\nexit 99\n' >/tmp/shim/pkexec
chmod 755 /tmp/shim/pkexec
export PATH="/tmp/shim:$PATH"
export PIKKO_CONVERT_OFFLINE=1

home_hash() { find /home -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1; }
tree_hash() {
  (
    cd /
    for d in etc/systemd usr/share/wayland-sessions usr/share/xsessions etc/alternatives \
      etc/default/grub.d var/lib/dpkg/alternatives etc/X11/default-display-manager etc/os-release; do
      [ -e "$d" ] && find "$d" \( -type f -o -type l \) -print0
    done | sort -z | while IFS= read -r -d '' f; do
      if [ -L "$f" ]; then
        # Same rule as t_table: unit links under etc/systemd compare by where they resolve.
        case "$f" in
          etc/systemd/*) printf 'L %s -> %s\n' "$f" "$(readlink -f "$f")" ;;
          *) printf 'L %s -> %s\n' "$f" "$(readlink "$f")" ;;
        esac
      else
        printf 'F %s %s %s\n' "$f" "$(stat -c %a "$f")" "$(sha256sum <"$f" | cut -d' ' -f1)"
      fi
    done
    dpkg-divert --list
  )
}
dm_target() {
  local l=/etc/systemd/system/display-manager.service
  if [ -L "$l" ]; then basename "$(readlink "$l")"; else echo none; fi
}

case "$(dm_target)" in gdm.service | gdm3.service) ;; *) fail "pre-state: display manager is $(dm_target)" ;; esac
PRE="$(tree_hash | sha256sum | cut -d" " -f1)"
tree_hash >/tmp/tree0.txt
HOME0="$(home_hash)"

"$HELPER" apply || fail "helper apply failed on the desktop image"
[ "$(dm_target)" = greetd.service ] || fail "after apply: display manager is $(dm_target)"
pikko-convert --status --json | grep -q '"state": "Applied"' || fail "status is not Applied"
[ "$(home_hash)" = "$HOME0" ] || fail "apply changed a file under /home"

pikko-convert --undo || fail "pikko-convert --undo failed"
[ ! -e /tmp/pkexec-called ] || fail "pikko-convert --undo as root called pkexec"
tree_hash >/tmp/tree1.txt
if ! diff -u /tmp/tree0.txt /tmp/tree1.txt >&2; then fail "after undo the tree differs from the pre-state"; fi
[ "$(tree_hash | sha256sum | cut -d' ' -f1)" = "$PRE" ] || fail "tree hash differs after undo"
[ "$(home_hash)" = "$HOME0" ] || fail "undo changed a file under /home"
pikko-convert --status --json | grep -q '"can_undo": false' || fail "status after undo: can_undo is not false"
echo "PIKKO-OS DESKTOP PACKAGE TEST OK"
