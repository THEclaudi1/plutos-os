#!/usr/bin/env bash
# Runs INSIDE the pikko-ubuntu-desktop container (see t_table.sh). Root, throwaway.
set -euo pipefail

H=/bin-under-test/convert-table-harness
fail() { echo "FAIL: $*" >&2; exit 1; }
log() { echo "[t_table] $*" >&2; }

[ -f /etc/pikko-test-container ] || fail "not in the pikko-ubuntu-desktop container"
[ "$(id -u)" = 0 ] || fail "needs root"
[ -x "$H" ] || fail "no harness at $H"

if [ -n "${BOOT_THEME_SRC:-}" ]; then
  log "using the real pikko-boot-theme from $BOOT_THEME_SRC"
  install -m 755 "$BOOT_THEME_SRC" /usr/sbin/pikko-boot-theme
fi

home_hash() { find /home -type f | sort | xargs sha256sum | sha256sum | cut -d' ' -f1; }
pkg_list() { dpkg-query -W -f='${Package} ${Version} ${db:Status-Abbrev}\n' | sort; }
alt_query() { update-alternatives --query default.plymouth 2>&1 || true; }
sessions() { find /usr/share/wayland-sessions /usr/share/xsessions -maxdepth 1 -name '*.desktop' -printf '%f\n' 2>/dev/null | sort -u || true; }
grubd() { find /etc/default/grub.d -type f -printf '%p %m\n' 2>/dev/null | sort || true; }
tree_dump() {
  (
    cd /
    for d in etc/systemd usr/share/wayland-sessions usr/share/xsessions etc/alternatives \
      etc/default/grub.d var/lib/dpkg/alternatives etc/X11/default-display-manager etc/os-release; do
      [ -e "$d" ] && find "$d" \( -type f -o -type l \) -print0
    done | sort -z | while IFS= read -r -d '' f; do
      if [ -L "$f" ]; then
        # systemctl enable writes the resolved unit path (/usr/lib/systemd/system/gdm.service) where
        # the package scripts wrote the alias path (/lib/systemd/system/gdm3.service): the same unit,
        # so links under etc/systemd compare by where they resolve to.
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
tree_hash() { tree_dump | sha256sum | cut -d' ' -f1; }
enabled() { systemctl --root=/ is-enabled "$1" 2>/dev/null || true; }
# On Ubuntu 26.04 the unit file is gdm.service and gdm3.service is a symlink to it; the
# display-manager.service alias points at whichever name was enabled.
dm_target() { # basename of the display-manager alias target, or "none"
  local l=/etc/systemd/system/display-manager.service
  if [ -L "$l" ]; then basename "$(readlink "$l")"; else echo none; fi
}

# ---- the pre-state: a freshly installed Ubuntu desktop with the stubs ------------------
dpkg -s gnome-shell | grep -q '^Status: install ok installed' || fail "gnome-shell is not installed"
dpkg -s gnome-keyring | grep -q '^Status: install ok installed' || fail "gnome-keyring is not installed"
for p in pikko-desktop pikko-greeter pikko-branding pikko-apps pikko-labwc; do
  dpkg -s "$p" | grep -q '^Status: install ok installed' || fail "stub $p is not installed"
done
case "$(dm_target)" in gdm.service | gdm3.service) ;; *) fail "pre-state: display manager is $(dm_target)" ;; esac
log "pre-state: display-manager.service -> $(dm_target); gdm.service is $(enabled gdm.service), gdm3.service is $(enabled gdm3.service)"
[ "$(enabled greetd.service)" != enabled ] || fail "pre-state: greetd.service is enabled"

HOME0="$(home_hash)"
OSREL0="$(sha256sum /etc/os-release | cut -d' ' -f1)"
PKGS0="$(pkg_list)"
KEYV0="$(dpkg -V gnome-keyring 2>&1 || true)"
ALT0="$(alt_query)"
GRUBD0="$(grubd)"
SESS0="$(sessions)"
TREE0="$(tree_hash)"
tree_dump >/tmp/tree0.txt
log "sessions offered before: $(echo "$SESS0" | tr '\n' ' ')"
echo "$SESS0" | grep -q '^ubuntu.desktop$' || fail "no ubuntu.desktop session in a real Ubuntu desktop?"
echo "$SESS0" | grep -q '^gnome.desktop$' || log "note: Ubuntu 26.04 ships only ubuntu.desktop (no gnome*.desktop, no xsessions)"

# ---- convert ------------------------------------------------------------------------------
"$H" apply || fail "convert (apply) failed"

# GDM off, greetd on, the alias points at greetd.
[ "$(enabled gdm.service)" != enabled ] || fail "gdm.service is still enabled"
[ "$(enabled gdm3.service)" != enabled ] || fail "gdm3.service is still enabled"
[ "$(enabled greetd.service)" = enabled ] || fail "greetd.service is $(enabled greetd.service), wanted enabled"
[ "$(dm_target)" = greetd.service ] || fail "display-manager.service points at $(dm_target), wanted greetd.service"
echo "ok: gdm.service disabled, greetd.service enabled"

# The Ubuntu and GNOME session files are gone from their paths and are diverted; only Pikko's remain.
LEFT="$(sessions | grep -v '^pikko' || true)"
[ -z "$LEFT" ] || fail "session files still offered (the catalog data is missing them): $LEFT"
for f in $(echo "$SESS0" | grep -v '^pikko'); do
  for d in /usr/share/wayland-sessions /usr/share/xsessions; do
    if [ -e "$d/$f.pikko-diverted" ]; then
      dpkg-divert --list | grep -q "$d/$f" || fail "$d/$f moved but is not in dpkg-divert --list"
    fi
  done
done
DIV="$(dpkg-divert --list | grep -c 'pikko-diverted' || true)"
WANT_DIV="$(find /usr/share/wayland-sessions /usr/share/xsessions -maxdepth 1 -name '*.pikko-diverted' 2>/dev/null | wc -l || true)"
[ "$DIV" -ge 1 ] && [ "$DIV" = "$WANT_DIV" ] || fail "diverted $DIV in dpkg-divert --list but $WANT_DIV files moved"
[ -e /usr/share/wayland-sessions/pikko-preview.desktop ] || fail "Plutos's own session vanished"
echo "ok: session files diverted ($DIV), Plutos's session kept"

# /etc/os-release byte-identical; the GNOME packages, keyring and apps untouched.
[ "$(sha256sum /etc/os-release | cut -d' ' -f1)" = "$OSREL0" ] || fail "/etc/os-release changed"
dpkg -s gnome-shell | grep -q '^Status: install ok installed' || fail "gnome-shell no longer installed"
dpkg -s gnome-keyring | grep -q '^Status: install ok installed' || fail "gnome-keyring no longer installed"
[ "$(pkg_list)" = "$PKGS0" ] || fail "the installed package list changed (firefox, libreoffice, anything)"
[ "$(dpkg -V gnome-keyring 2>&1 || true)" = "$KEYV0" ] || fail "gnome-keyring files changed"
echo "ok: /etc/os-release identical, packages and keyring untouched"

# Homes untouched.
[ "$(home_hash)" = "$HOME0" ] || fail "a file under /home changed"
echo "ok: home checksums unchanged"

# Boot splash and menu switched (by the boot-theme script, test double or real).
case "$(alt_query)" in *"Value: /usr/share/plymouth/themes/pikko/pikko.plymouth"*) ;; *) fail "the boot splash is not Plutos's: $(alt_query)" ;; esac
[ -f /etc/default/grub.d/90-pikko.cfg ] || fail "no /etc/default/grub.d/90-pikko.cfg"
grep -q '^GRUB_THEME=' /etc/default/grub.d/90-pikko.cfg || fail "the boot menu theme is not set"
echo "ok: boot splash and menu switched"

# The stub pikko-desktop ships SP1 Task 6's skip drop-ins at their final paths; the condition
# script keeps the unit out of a Pikko session. (GNOME first-run, update notifier and Software
# are checked by eye at Task 16.)
for u in localsearch-3 tracker-miner-fs-3 evolution-source-registry evolution-calendar-factory evolution-addressbook-factory; do
  f="/usr/lib/systemd/user/$u.service.d/pikko-skip.conf"
  [ -f "$f" ] || fail "missing skip drop-in $f"
  grep -qx 'ExecCondition=/usr/libexec/pikko/pikko-not-in-pikko' "$f" || fail "$f has no ExecCondition"
done
rc=0; XDG_CURRENT_DESKTOP=Pikko:wlroots /usr/libexec/pikko/pikko-not-in-pikko || rc=$?
[ "$rc" = 1 ] || fail "pikko-not-in-pikko did not refuse in a Plutos session"
XDG_CURRENT_DESKTOP=ubuntu:GNOME /usr/libexec/pikko/pikko-not-in-pikko || fail "pikko-not-in-pikko refused in a GNOME session"
echo "ok: skip drop-ins in place"

grep -q '"state": "Applied"' /var/lib/pikko/conversion.json || fail "journal is not Applied"

# ---- undo: the whole pre-state returns --------------------------------------------------------
"$H" undo || fail "undo failed"
case "$(dm_target)" in gdm.service | gdm3.service) ;; *) fail "after undo: display manager is $(dm_target)" ;; esac
[ "$(enabled greetd.service)" != enabled ] || fail "after undo: greetd.service is enabled"
[ "$(sessions)" = "$SESS0" ] || fail "after undo: the session files differ"
[ "$(alt_query)" = "$ALT0" ] || fail "after undo: the boot splash alternative differs"
[ "$(grubd)" = "$GRUBD0" ] || fail "after undo: /etc/default/grub.d differs"
[ "$(home_hash)" = "$HOME0" ] || fail "after undo: a home file changed"
[ "$(pkg_list)" = "$PKGS0" ] || fail "after undo: packages differ"
if [ "$(tree_hash)" != "$TREE0" ]; then
  tree_dump >/tmp/tree1.txt
  diff /tmp/tree0.txt /tmp/tree1.txt >&2 || true
  fail "after undo: the pre-state tree hash did not return"
fi
grep -q '"state": "Undone"' /var/lib/pikko/conversion.json || fail "journal is not Undone"
echo "ok: undo returns the pre-state tree"

echo "CONVERT TABLE OK"
