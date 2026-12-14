#!/usr/bin/env bash
# App test: the rig has what the built-in apps need (GIO, zsh, gvfs, a private
# session bus helper, desktop-file-utils) and with-bus.sh does its one job.
# The bus command is single-quoted so the inner shell expands it.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
trap rig_down EXIT

rig_up

gio --version >/dev/null
zsh --version >/dev/null
desktop-file-validate --help >/dev/null 2>&1 || command -v desktop-file-validate >/dev/null
if [ ! -x /usr/libexec/gvfsd ] && ! command -v gvfsd >/dev/null; then
  echo "gvfsd is not in the image" >&2
  exit 1
fi
pkg-config --exists vte-2.91-gtk4

WB=desktop/docker/rig/with-bus.sh
[ -x "$WB" ] || { echo "$WB is missing or not executable" >&2; exit 1; }

# The bus helper starts a private bus and cleans it up.
names="$("$WB" gdbus call --session --dest org.freedesktop.DBus \
  --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.ListNames)"
case "$names" in *org.freedesktop.DBus*) ;; *) echo "no bus names: $names" >&2; exit 1 ;; esac

# It sets only DBUS_SESSION_BUS_ADDRESS: the command sees it, we do not.
addr="$("$WB" bash -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS"')"
[ -n "$addr" ] || { echo "no bus address exported" >&2; exit 1; }

# A trash listing works (gvfs starts by D-Bus activation).
"$WB" gio list trash:///

# The exit status of the command passes through.
rc=0
"$WB" bash -c 'exit 7' || rc=$?
[ "$rc" = 7 ] || { echo "exit status lost: $rc" >&2; exit 1; }
echo "runner selftest ok"
