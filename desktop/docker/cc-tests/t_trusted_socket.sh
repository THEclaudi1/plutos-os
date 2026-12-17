#!/usr/bin/env bash
# The pikko-labwc trusted-socket patch: with PIKKO_WL_DIR set, labwc makes that
# folder 0700, listens only there, and exports the absolute WAYLAND_DISPLAY to
# its own environment, which the -s startup command (checked below) sees. A folder with other
# permissions or another owner stops labwc, with a message naming the folder.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-trusted.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"

# Happy path through the rig.
rig_up --trusted
rig_assert_eq "$(stat -c %a "$RIG_RUNTIME/pikko-wl")" 700 "trusted folder is mode 700"
rig_assert_eq "$(find "$RIG_RUNTIME" -maxdepth 1 -name 'wayland-*' | wc -l | tr -d ' ')" 0 "no wayland-* in XDG_RUNTIME_DIR"
rig_assert_eq "$(rig_output_names | grep -c '^HEADLESS-1$')" 1 "wlr-randr lists HEADLESS-1 on the absolute path"
rig_assert_eq "$WAYLAND_DISPLAY" "$(rig_real_display)" "rig exported the absolute path"

# A second labwc with a private runtime dir, for the -s check and the failures.
# Prints labwc's exit status; its output lands in $TMP/<name>.log.
private_labwc() { # NAME DIR [-s CMD]
  local name="$1" dir="$2"; shift 2
  local rt="$TMP/rt-$name" rc=0
  mkdir -p "$rt" "$TMP/cfg-$name"
  chmod 700 "$rt"
  (
    unset WAYLAND_DISPLAY
    export XDG_RUNTIME_DIR="$rt" PIKKO_WL_DIR="$dir"
    timeout 20 "$RIG_LABWC" -C "$TMP/cfg-$name" "$@" >"$TMP/$name.log" 2>&1
  ) || rc=$?
  echo "$rc"
}

# -s sees the absolute WAYLAND_DISPLAY, and stops labwc so the call returns.
D="$TMP/wl-start"
mkdir -p "$D"; chmod 700 "$D"
# labwc runs -s without a shell, so the command is a script file.
printf '#!/bin/sh\nprintenv WAYLAND_DISPLAY > "%s/seen"\nkill "$PPID"\n' "$TMP" >"$TMP/start.sh"
chmod +x "$TMP/start.sh"
rc="$(private_labwc start "$D" -s "$TMP/start.sh")"
rig_assert_eq "$(cat "$TMP/seen" 2>/dev/null || true)" "$D/wayland-0" "-s startup command sees the absolute WAYLAND_DISPLAY"
rig_assert_eq "$(find "$TMP/rt-start" -maxdepth 1 -name 'wayland-*' | wc -l | tr -d ' ')" 0 "private runtime dir has no wayland-*"

# A missing folder is created, mode 700.
D="$TMP/wl-new"
rc="$(private_labwc created "$D" -s "$TMP/start.sh")"
rig_assert_eq "$(stat -c %a "$D")" 700 "labwc creates a missing folder as 700"
rig_assert_eq "$(cat "$TMP/seen")" "$D/wayland-0" "-s sees the path of the folder labwc created"
: "$rc"

# Failure: folder exists with mode 755.
D="$TMP/wl-755"
mkdir -p "$D"; chmod 755 "$D"
rc="$(private_labwc perm "$D")"
[ "$rc" -ne 0 ] || { echo "labwc started on a 755 folder" >&2; exit 1; }
rig_assert_eq "$(grep -cF "$D" "$TMP/perm.log")" 1 "mode-755 failure names the folder"

# Failure: a folder owned by another user. The test cannot create one (no
# sudo), so it uses the image's own root-owned mode-700 /root: right mode,
# wrong owner, so only the owner check can be what stops labwc.
OTHER=/root
rig_assert_eq "$(stat -c '%a %u' "$OTHER")" "700 0" "/root is a root-owned 0700 folder in this image"
rc="$(private_labwc owner "$OTHER")"
[ "$rc" -ne 0 ] || { echo "labwc started on another user's folder" >&2; exit 1; }
rig_assert_eq "$(grep -cF "$OTHER" "$TMP/owner.log")" 1 "foreign-owner failure names the folder"
rig_assert_eq "$(grep -ci 'owned by' "$TMP/owner.log")" 1 "foreign-owner failure says it is the owner"
