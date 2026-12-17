#!/usr/bin/env bash
# Runs INSIDE the pikko-ubuntu-desktop container (see t_removal.sh). Simulation only.
set -euo pipefail
fail() { echo "FAIL: $*" >&2; exit 1; }
[ -f /etc/pikko-test-container ] || fail "not in the pikko-ubuntu-desktop container"

LIST=/src/os/core/data/gnome-remove.list
PKGS="$(grep -v '^[[:space:]]*#' "$LIST" | grep -v '^[[:space:]]*$' | tr '\n' ' ')"
echo "[t_removal] list: $PKGS"
apt-get update -qq >/dev/null
# shellcheck disable=SC2086
SIM="$(apt-get -s remove $PKGS)"
REMV="$(echo "$SIM" | sed -n 's/^Remv \([^ ]*\).*/\1/p' | sort)"
echo "[t_removal] apt would remove $(echo "$REMV" | wc -l) packages:"
echo "$REMV" | tr '\n' ' '
echo

for p in $PKGS; do
  echo "$REMV" | grep -qx "$p" || fail "$p is in the list but the simulation does not remove it"
done
# Never the Pikko packages, the keyring, the user's apps or what other desktops share.
BAD="$(echo "$REMV" | grep -E '^(pikko-.*|gnome-keyring|firefox|libreoffice-.*|gsettings-desktop-schemas|nautilus|gnome-text-editor)$' || true)"
[ -z "$BAD" ] || fail "removal_never_takes_pikko_keyring_or_user_apps: the simulation lists: $BAD"
echo "removal_never_takes_pikko_keyring_or_user_apps: ok"
echo "REMOVAL SIM OK"
