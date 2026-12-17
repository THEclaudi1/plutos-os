#!/usr/bin/env bash
# Image build step of ubuntu-desktop.Dockerfile: put the container into the state of a
# freshly installed Ubuntu desktop (GDM is the enabled display manager, greetd is
# installed but off) and add two users with files. Throwaway container only.
set -euo pipefail

# The package scripts of greetd may have switched it on; a fresh Ubuntu has GDM on.
systemctl disable greetd.service >/dev/null 2>&1 || true
# Ubuntu enables it under the name gdm3.service (a symlink to gdm.service); mirror that if the
# package scripts did not already (no systemd as PID 1 in a container build).
[ -L /etc/systemd/system/display-manager.service ] || systemctl enable gdm3.service >/dev/null 2>&1
echo /usr/sbin/gdm3 >/etc/X11/default-display-manager

for u in alice bob; do
  id "$u" >/dev/null 2>&1 || useradd --create-home --shell /bin/bash "$u"
  d="/home/$u"
  mkdir -p "$d/Documents" "$d/Pictures" "$d/.config/gtk-3.0" "$d/.local/share/keyrings" "$d/.mozilla"
  printf 'tax notes of %s\n' "$u" >"$d/Documents/notes.txt"
  head -c 4096 /dev/urandom >"$d/Pictures/holiday.jpg"
  printf '[Settings]\ngtk-application-prefer-dark-theme=1\n' >"$d/.config/gtk-3.0/settings.ini"
  printf 'not a real keyring of %s\n' "$u" >"$d/.local/share/keyrings/login.keyring"
  printf 'user_pref("fake", true);\n' >"$d/.mozilla/prefs.js"
  chown -R "$u:$u" "$d"
done
