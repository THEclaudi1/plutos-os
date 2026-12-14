#!/usr/bin/env bash
# Runs INSIDE the clean Ubuntu root built by package-test.sh (root, throwaway, private
# mount namespace). Not meant to be run by hand.
set -euo pipefail

fail() { echo "FAIL: $*" >&2; exit 1; }
log() { echo "[package-inside] $*" >&2; }
HELPER=/usr/libexec/pikko/pikko-convert-helper

# Services must never start while packages install in a root with no init.
printf '#!/bin/sh\nexit 101\n' >/usr/sbin/policy-rc.d
chmod 755 /usr/sbin/policy-rc.d
apt-get update -qq

# ---- the pre-state: a machine with GDM enabled, sessions and a person's files ----------
mkdir -p /usr/lib/systemd/system /etc/X11 /usr/share/wayland-sessions /usr/share/xsessions \
  /home/alice/Documents /var/lib/pikko
cat >/usr/lib/systemd/system/gdm.service <<UNIT
[Unit]
Description=Fake gdm (test only)

[Service]
ExecStart=/bin/true

[Install]
Alias=display-manager.service
WantedBy=graphical.target
UNIT
echo /usr/sbin/gdm3 >/etc/X11/default-display-manager
for f in wayland-sessions/ubuntu xsessions/ubuntu; do
  printf '[Desktop Entry]\nName=Fake session\nExec=/bin/true\nType=Application\n' >"/usr/share/$f.desktop"
done
echo "alice's essay" >/home/alice/Documents/essay.txt
systemctl --root=/ enable gdm.service >/dev/null 2>&1

enabled() { systemctl --root=/ is-enabled "$1" 2>&1 || true; }
dm_target() {
  local l=/etc/systemd/system/display-manager.service
  if [ -L "$l" ]; then basename "$(readlink "$l")"; else echo none; fi
}
sessions() { find /usr/share/wayland-sessions /usr/share/xsessions -maxdepth 1 -type f -print0 | sort -z | xargs -0 sha256sum; }
home_hash() { find /home -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1; }
tree_hash() {
  (
    cd /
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
    dpkg-divert --list
  ) | sha256sum | cut -d' ' -f1
}

[ "$(dm_target)" = gdm.service ] || fail "pre-state: display manager is $(dm_target)"
GDM0="$(enabled gdm.service)"
DM0="$(dm_target)"
SESS0="$(sessions)"
HOME0="$(home_hash)"
find /etc/systemd -type l -printf '%p -> %l\n' | sort >/tmp/sysd0.txt
log "pre-state: gdm.service is $GDM0, display-manager.service -> $DM0"

# ---- install pikko-os and pikko-convert with the stub dependencies ------------------------
log "apt-get install"
apt-get install -y --no-install-recommends /debs/*.deb >/tmp/apt-install.log 2>&1 ||
  { cat /tmp/apt-install.log >&2; fail "apt-get install failed"; }
for p in pikko-os pikko-convert; do
  dpkg -s "$p" | grep -q '^Status: install ok installed' || fail "$p is not installed"
done
dpkg -s greetd | grep -q '^Status: install ok installed' || fail "greetd was not pulled in"

[ "$(enabled gdm.service)" = "$GDM0" ] || fail "installing changed gdm.service: $(enabled gdm.service), was $GDM0"
[ "$(dm_target)" = "$DM0" ] || fail "installing moved display-manager.service to $(dm_target)"
find /etc/systemd -type l -printf '%p -> %l\n' | sort >/tmp/sysd1.txt
# Every unit link that was there is still there and unchanged. Other packages that the
# metapackage pulls in (snapper, plymouth, greetd) may add links for their own units;
# those are listed, and none of them may be the display-manager alias.
if [ -n "$(comm -23 /tmp/sysd0.txt /tmp/sysd1.txt)" ]; then
  comm -23 /tmp/sysd0.txt /tmp/sysd1.txt >&2
  fail "installing removed or changed a unit link under /etc/systemd"
fi
log "unit links added by the dependencies:"
comm -13 /tmp/sysd0.txt /tmp/sysd1.txt >&2
if comm -13 /tmp/sysd0.txt /tmp/sysd1.txt | grep -q 'display-manager'; then
  fail "installing added a display-manager link"
fi
# Nothing under the session directories moved: every file there before is there, unchanged.
sessions >/tmp/sess1.txt
while read -r sum path; do
  grep -q "^$sum  $path\$" /tmp/sess1.txt || fail "session file moved or changed: $path"
done <<<"$SESS0"
[ "$(home_hash)" = "$HOME0" ] || fail "installing changed a file under /home"
echo "ok: installing is inert (gdm.service $GDM0, sessions and homes unchanged)"

for ext in preinst postinst prerm postrm; do
  for p in pikko-os pikko-convert; do
    [ ! -e "/var/lib/dpkg/info/$p.$ext" ] || fail "/var/lib/dpkg/info/$p.$ext exists"
  done
done
echo "ok: no maintainer scripts installed"

# ---- polkit knows the action and names the helper ----------------------------------------
mkdir -p /run/dbus
rm -f /run/dbus/pid
dbus-daemon --system --fork
/usr/lib/polkit-1/polkitd --no-debug >/tmp/polkitd.log 2>&1 &
POLKITD=$!
ok=0
for _ in $(seq 1 40); do
  if pkaction --action-id org.pikkoos.convert --verbose >/tmp/pkaction.txt 2>&1; then ok=1; break; fi
  sleep 0.5
done
[ "$ok" = 1 ] || { cat /tmp/pkaction.txt /tmp/polkitd.log >&2; fail "pkaction could not show org.pikkoos.convert"; }
cat /tmp/pkaction.txt >&2
grep -q "org.freedesktop.policykit.exec.path.*$HELPER" /tmp/pkaction.txt || fail "pkaction does not show the helper path"
grep -q 'implicit active:.*auth_admin_keep' /tmp/pkaction.txt || fail "the action is not auth_admin_keep for the active session"
kill "$POLKITD" 2>/dev/null || true
pkill dbus-daemon 2>/dev/null || true
echo "ok: pkaction shows org.pikkoos.convert with the helper path"

# ---- the real helper, offline, then the CLI undo --------------------------------------------
install -m 755 /tmp/helper-hooks "$HELPER"   # the shipped helper, built with test-hooks
mkdir -p /tmp/shim
printf '#!/bin/sh\necho called >/tmp/pkexec-called\nexit 99\n' >/tmp/shim/pkexec
chmod 755 /tmp/shim/pkexec
export PATH="/tmp/shim:$PATH"
export PIKKO_CONVERT_OFFLINE=1

PRE="$(tree_hash)"
"$HELPER" status --json | grep -q '"can_undo": false' || fail "status before: can_undo is not false"
"$HELPER" apply || fail "helper apply failed"
[ "$(dm_target)" = greetd.service ] || fail "after apply: display manager is $(dm_target)"
[ "$(tree_hash)" != "$PRE" ] || fail "after apply: nothing changed"
pikko-convert --status --json | grep -q '"state": "Applied"' || fail "status after apply is not Applied"
pikko-convert --status --json | grep -q '"can_undo": true' || fail "status after apply: can_undo is not true"
[ "$(stat -c %a /run/pikko/convert-progress)" = 644 ] || fail "progress file is not 0644"
tail -n1 /run/pikko/convert-progress | grep -q '"done"' || fail "no progress line"
pikko-convert --undo || fail "pikko-convert --undo failed"
[ ! -e /tmp/pkexec-called ] || fail "pikko-convert --undo as root called pkexec"
[ "$(tree_hash)" = "$PRE" ] || fail "after undo the tree differs from the pre-state"
[ "$(dm_target)" = "$DM0" ] || fail "after undo: display manager is $(dm_target)"
pikko-convert --status --json | grep -q '"can_undo": false' || fail "status after undo: can_undo is not false"
pikko-convert --undo | grep -qi 'nothing to undo' || fail "second undo does not say nothing to undo"
"$HELPER" apply --root / 2>/dev/null && fail "helper accepted --root"
unset PIKKO_CONVERT_OFFLINE
echo "ok: helper apply then pikko-convert --undo returns the pre-state"

# ---- purge keeps the journal and the homes -------------------------------------------------
JOURNAL=/var/lib/pikko/conversion.json
[ -f "$JOURNAL" ] || fail "no journal to check"
J0="$(sha256sum "$JOURNAL")"
HOME1="$(home_hash)"
apt-get purge -y pikko-os pikko-convert >/tmp/apt-purge.log 2>&1 || { cat /tmp/apt-purge.log >&2; fail "purge failed"; }
for f in /usr/bin/pikko-convert "$HELPER" /usr/share/polkit-1/actions/org.pikkoos.convert.policy \
  /usr/share/applications/pikko-convert.desktop /usr/share/doc/pikko-convert/README \
  /usr/share/doc/pikko-os/README; do
  [ ! -e "$f" ] || fail "purge left $f"
done
dpkg -l pikko-os pikko-convert 2>/dev/null | grep -q '^ii' && fail "a package is still installed after purge"
[ "$(sha256sum "$JOURNAL")" = "$J0" ] || fail "purge changed the journal"
[ "$(home_hash)" = "$HOME1" ] || fail "purge changed a file under /home"
[ "$(home_hash)" = "$HOME0" ] || fail "/home differs from the start"
echo "ok: purge removed the package files and left the journal and /home alone"
