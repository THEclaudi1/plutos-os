#!/usr/bin/env bash
# Builds the stub debs (build role) for the image work. Each stub has the final name of
# a package from sub-projects 1-5 and carries only the final file paths named in those
# specs, with trivial content and no maintainer scripts, no dependencies.
#   os/docker/stubs/build-stubs.sh OUTDIR
# Stubs: pikko pikko-greeter pikko-branding pikko-apps pikko-desktop pikko-labwc
# pikko-branding also ships a test-double /usr/sbin/pikko-boot-theme (see below) which
# the real script from SP3 Task 8 replaces. STUB_VERSION overrides the version.
set -euo pipefail

[ "$#" -eq 1 ] || { echo "usage: build-stubs.sh OUTDIR" >&2; exit 2; }
OUT="$1"
VERSION="${STUB_VERSION:-0.0.0~stub1}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

# put PKG PATH [MODE]: create PATH in the staging tree of PKG, content from stdin.
put() {
  local pkg="$1" path="$2" mode="${3:-644}"
  mkdir -p "$T/$pkg$(dirname "$path")"
  cat >"$T/$pkg$path"
  chmod "$mode" "$T/$pkg$path"
}

finish() { # PKG DESCRIPTION
  local pkg="$1" desc="$2"
  mkdir -p "$T/$pkg/DEBIAN"
  cat >"$T/$pkg/DEBIAN/control" <<CTL
Package: $pkg
Version: $VERSION
Architecture: all
Maintainer: Plutos OS <noreply@invalid.example>
Section: misc
Priority: optional
Description: $desc
 Stub for tests only: carries the final file paths and no behaviour.
CTL
  find "$T/$pkg" -type d -exec chmod 755 {} +
  local deb="$OUT/${pkg}_${VERSION}_all.deb"
  if ! dpkg-deb --build --root-owner-group "$T/$pkg" "$deb" >/dev/null 2>&1; then
    # Under amd64 emulation on an Apple-silicon host, GNU tar fails with "Cannot stat:
    # Function not implemented" on a file named on its command line, which is how
    # dpkg-deb calls it. Assemble the same deb by hand, letting tar recurse a directory.
    rm -f "$deb"
    local w="$T/$pkg.ar"
    mkdir -p "$w"
    printf '2.0\n' >"$w/debian-binary"
    tar -C "$T/$pkg/DEBIAN" --owner=0 --group=0 --numeric-owner -czf "$w/control.tar.gz" .
    tar -C "$T/$pkg" --exclude=./DEBIAN --owner=0 --group=0 --numeric-owner -czf "$w/data.tar.gz" .
    (cd "$w" && ar rc "$deb" debian-binary control.tar.gz data.tar.gz)
  fi
  echo "built $deb"
}

placeholder() { echo "# stub"; }

# ---- pikko (agentd and the pikko command, core/packaging) ---------------------------
put pikko /usr/bin/pikko 755 <<'EOF'
#!/bin/sh
exit 0
EOF
put pikko /usr/bin/agentd 755 <<'EOF'
#!/bin/sh
exit 0
EOF
put pikko /usr/lib/systemd/user/pikko-agentd.service <<'EOF'
[Unit]
Description=Plutos agent (stub)

[Service]
ExecStart=/usr/bin/agentd
EOF
finish pikko "Plutos agent and command (stub)"

# ---- pikko-desktop (SP1 Task 6, 15) -----------------------------------------------
put pikko-desktop /usr/share/wayland-sessions/pikko-preview.desktop <<'EOF'
[Desktop Entry]
Name=Plutos (preview)
Comment=Plutos desktop
Exec=/usr/bin/pikko-session
Type=Application
DesktopNames=Pikko;wlroots
EOF
put pikko-desktop /usr/bin/pikko-session 755 <<'EOF'
#!/bin/sh
exit 0
EOF
put pikko-desktop /usr/libexec/pikko/pikko-not-in-pikko 755 <<'EOF'
#!/bin/sh
# Exits 1 when XDG_CURRENT_DESKTOP starts with Pikko (so a skipped unit is skipped).
case "${XDG_CURRENT_DESKTOP:-}" in Pikko*) exit 1 ;; esac
exit 0
EOF
for u in localsearch-3.service tracker-miner-fs-3.service evolution-source-registry.service \
  evolution-calendar-factory.service evolution-addressbook-factory.service; do
  put pikko-desktop "/usr/lib/systemd/user/$u.d/pikko-skip.conf" <<'EOF'
[Service]
ExecCondition=/usr/libexec/pikko/pikko-not-in-pikko
EOF
done
put pikko-desktop /usr/share/xdg-desktop-portal/pikko-portals.conf <<'EOF'
[preferred]
default=gtk
org.freedesktop.impl.portal.Screenshot=wlr
org.freedesktop.impl.portal.ScreenCast=wlr
EOF
put pikko-desktop /usr/share/pikko/labwc/rc.xml < <(placeholder)
put pikko-desktop /usr/share/pikko/wallpapers/README < <(placeholder)
put pikko-desktop /usr/share/themes/Pikko/labwc/themerc < <(placeholder)
finish pikko-desktop "Plutos desktop (stub)"

# ---- pikko-greeter (SP3 Task 17) ---------------------------------------------------
put pikko-greeter /usr/share/pikko/greeter/greetd.toml <<'EOF'
[terminal]
vt = 1
switch = true

[default_session]
command = "labwc -C /usr/share/pikko/greeter/labwc -S /usr/libexec/pikko/pikko-greeter"
user = "pikko-greeter"
EOF
put pikko-greeter /usr/share/pikko/greeter/greetd-switch.toml <<'EOF'
[terminal]
vt = "next"
switch = true

[default_session]
command = "labwc -C /usr/share/pikko/greeter/labwc -S \"/usr/libexec/pikko/pikko-greeter --switch\""
user = "pikko-greeter"
EOF
put pikko-greeter /usr/share/pikko/greeter/labwc/rc.xml < <(placeholder)
put pikko-greeter /usr/lib/systemd/system/greetd.service.d/pikko.conf <<'EOF'
[Service]
ExecStart=
ExecStart=/usr/sbin/greetd --config /usr/share/pikko/greeter/greetd.toml
EOF
for b in pikko-greeter pikko-lock; do
  put pikko-greeter "/usr/libexec/pikko/$b" 755 <<'EOF'
#!/bin/sh
exit 0
EOF
done
put pikko-greeter /usr/lib/systemd/user/pikko-lock.service <<'EOF'
[Unit]
Description=Plutos lock screen (stub)

[Service]
ExecStart=/usr/libexec/pikko/pikko-lock
EOF
finish pikko-greeter "Plutos greeter and lock (stub)"

# ---- pikko-branding (SP3 Task 8) with the pikko-boot-theme test-double --------------
put pikko-branding /usr/share/plymouth/themes/pikko/pikko.plymouth <<'EOF'
[Plymouth Theme]
Name=Plutos
Description=Plutos boot splash (stub)
ModuleName=script

[script]
ImageDir=/usr/share/plymouth/themes/pikko
ScriptFile=/usr/share/plymouth/themes/pikko/pikko.script
EOF
put pikko-branding /usr/share/plymouth/themes/pikko/pikko.script < <(placeholder)
put pikko-branding /usr/share/grub/themes/pikko/theme.txt <<'EOF'
# stub grub theme
title-text: ""
EOF
put pikko-branding /usr/sbin/pikko-boot-theme 755 <<'EOF'
#!/bin/sh
# TEST DOUBLE of SP3 Task 8's pikko-boot-theme: same command line and same effect on
# files, but it never regenerates the initramfs or the GRUB menu. Replaced by the real
# script when SP3 Task 8 is on the branch.
#   pikko-boot-theme [--dry-run] enable|disable|status
set -eu

ALT_LINK=/usr/share/plymouth/themes/default.plymouth
ALT_PATH=/usr/share/plymouth/themes/pikko/pikko.plymouth
DROPIN=/etc/default/grub.d/90-pikko.cfg

dry=0
if [ "${1:-}" = "--dry-run" ]; then dry=1; shift; fi
action="${1:-}"

say() { printf '%s\n' "$*"; }
run() { # words, then the command
  say "$1"
  shift
  [ "$dry" = 1 ] || "$@"
}

write_dropin() {
  mkdir -p /etc/default/grub.d
  {
    echo 'GRUB_THEME=/usr/share/grub/themes/pikko/theme.txt'
    echo 'GRUB_TIMEOUT_STYLE=menu'
    echo 'GRUB_TIMEOUT=5'
    echo 'GRUB_DEFAULT=saved'
    if [ "$(findmnt -no FSTYPE /boot 2>/dev/null || true)" != btrfs ]; then
      echo 'GRUB_SAVEDEFAULT=true'
    fi
  } >"$DROPIN"
}

case "$action" in
  enable)
    run "Switching the boot splash to Plutos's." sh -c "mkdir -p /usr/share/plymouth/themes && update-alternatives --install $ALT_LINK default.plymouth $ALT_PATH 200 >/dev/null && update-alternatives --set default.plymouth $ALT_PATH >/dev/null"
    run "Switching the boot menu to Plutos's look." write_dropin
    say "Not rebuilding the start-up files (test double)."
    ;;
  disable)
    run "Putting the boot menu back." rm -f "$DROPIN"
    run "Putting the boot splash back." sh -c "update-alternatives --remove default.plymouth $ALT_PATH >/dev/null 2>&1 || true"
    say "Not rebuilding the start-up files (test double)."
    ;;
  status)
    if [ -e "$DROPIN" ]; then say enabled; else say disabled; fi
    ;;
  *)
    echo "usage: pikko-boot-theme [--dry-run] enable|disable|status" >&2
    exit 2
    ;;
esac
EOF
finish pikko-branding "Plutos boot branding and boot-theme test double (stub)"

# ---- pikko-apps (SP5, SP7) ----------------------------------------------------------
put pikko-apps /usr/share/pikko/apps/README < <(placeholder)
for a in files docs photos; do
  put pikko-apps "/usr/share/applications/pikko-$a.desktop" <<EOF
[Desktop Entry]
Name=Plutos $a
Exec=/bin/true
Type=Application
NoDisplay=true
EOF
done
finish pikko-apps "Plutos apps (stub)"

# ---- pikko-labwc (SP2 Task 5-10) ------------------------------------------------------
put pikko-labwc /usr/share/pikko/labwc-stub/README < <(placeholder)
finish pikko-labwc "Plutos compositor (stub; does not provide or replace labwc)"
