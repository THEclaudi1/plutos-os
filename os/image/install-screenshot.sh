#!/usr/bin/env bash
# Boots an ISO with 8 GB of memory and a blank virtual disk, chooses "Install Plutos OS" in the
# GRUB menu, and saves screenshots of what the screen shows, so the installer's window can be
# checked (and driven, with PLAN). Run role only:
#   os/docker/os-run.sh --privileged --role run bash os/image/install-screenshot.sh ISO OUT_DIR
# Environment: INSTALL_MEM (MB, default 8192), INSTALL_DISK (default 20G), SHOT_EVERY (15 s),
# SHOT_MAX (900 s after the menu choice), GRUB_WAIT (seconds to hold the menu, default 90),
# SCREEN (WxH of the guest screen for clicks, default 1280x800) and PLAN: space-separated steps
# run in order after the menu choice, each "SECONDS:ACTION" where SECONDS is the wait before
# it and ACTION is a key name (ret, tab, spc, alt-n, ...) or click@X,Y.
# GRUB_APPEND: extra kernel words typed into the chosen entry's command line (GRUB's "e" editor), for
# example "console=ttyS0,115200 systemd.journald.forward_to_console=1", so the serial log
# ($OUT/qemu/serial-install.log) carries the live session's journal.
# KVM is used when QEMU_ALLOW_KVM=1 and /dev/kvm exists; otherwise TCG (slow).
set -euo pipefail
[ "${OS_ROLE:-}" = run ] || { echo "install-screenshot: run role only" >&2; exit 1; }
ISO="${1:?usage: install-screenshot.sh ISO OUT_DIR}"
OUT="${2:?usage: install-screenshot.sh ISO OUT_DIR}"
[ -s "$ISO" ] || { echo "install-screenshot: no ISO at $ISO" >&2; exit 1; }
mkdir -p "$OUT"
export QEMU_OUT="$OUT/qemu" QEMU_SMP="${QEMU_SMP:-4}" QEMU_USB_SNAPSHOT=1 QEMU_TABLET=1
# shellcheck source=os/docker/qemu.sh
. "$(cd "$(dirname "$0")/.." && pwd)/docker/qemu.sh"
rm -rf "$QEMU_OUT"
rm -f "$OUT"/shot-*.png
trap 'qemu_stop' EXIT
DISK="$OUT/blank.img"
qemu_disk_new "$DISK" "${INSTALL_DISK:-20G}"
SCREEN="${SCREEN:-1280x800}"
W="${SCREEN%x*}"
H="${SCREEN#*x}"

key() { _qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[{\"type\":\"qcode\",\"data\":\"$1\"}]}}" >/dev/null; }
keys() { # alt-n -> alt + n held together
  local IFS=- k json=""
  for k in $1; do json="$json{\"type\":\"qcode\",\"data\":\"$k\"},"; done
  _qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[${json%,}]}}" >/dev/null
}
typetext() { # TEXT: types it key by key
  local i c q
  for ((i = 0; i < ${#1}; i++)); do
    c="${1:i:1}"
    case "$c" in
      " ") q='{"type":"qcode","data":"spc"}' ;;
      ".") q='{"type":"qcode","data":"dot"}' ;;
      "=") q='{"type":"qcode","data":"equal"}' ;;
      ",") q='{"type":"qcode","data":"comma"}' ;;
      "-") q='{"type":"qcode","data":"minus"}' ;;
      "_") q='{"type":"qcode","data":"shift"},{"type":"qcode","data":"minus"}' ;;
      [A-Z]) q="{\"type\":\"qcode\",\"data\":\"shift\"},{\"type\":\"qcode\",\"data\":\"${c,,}\"}" ;;
      *) q="{\"type\":\"qcode\",\"data\":\"$c\"}" ;;
    esac
    _qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[$q]}}" >/dev/null
  done
}
t0="$(date +%s)"
shot() { # NAME
  qemu_screenshot "$OUT/shot-$(printf '%05d' $(($(date +%s) - t0)))-$1.png" || echo "install-screenshot: no screenshot for $1" >&2
}

qemu_start --name install --secureboot --mem "${INSTALL_MEM:-8192}" --usb-disk "$ISO" --disk "$DISK"
echo "install-screenshot: qemu started with ${INSTALL_MEM:-8192} MB, kvm=${QEMU_ALLOW_KVM:-0}"

# GRUB counts down 5 s and any key press stops the count; "up" on the first entry changes nothing,
# so pressing it holds the menu still until the menu is drawn and the second entry is chosen.
GRACE="${GRUB_WAIT:-90}"
while [ $(($(date +%s) - t0)) -lt "$GRACE" ]; do key up; sleep 2; done
shot menu
key down
sleep 1
shot menu-install-selected
if [ -n "${GRUB_APPEND:-}" ]; then
  key e
  sleep 2
  shot edit-open
  # The edit buffer is "setparams ...", an empty line, then the linux line.
  key down
  key down
  keys ctrl-e
  typetext " $GRUB_APPEND"
  sleep 1
  shot edit-typed
  keys ctrl-x
else
  key ret
fi
echo "install-screenshot: chose entry 2 (Install Plutos OS) at $(($(date +%s) - t0)) s"

# DEBUG_CMDS=FILE: after DEBUG_AFTER seconds, log in on the serial console (the kernel words need
# systemd.wants=serial-getty@ttyS0.service; the live user has no password) and type the file's lines.
if [ -n "${DEBUG_CMDS:-}" ]; then
  (
    sleep "${DEBUG_AFTER:-150}"
    qemu_serial_send "pikko"; sleep 4; qemu_serial_send ""; sleep 4
    while IFS= read -r line; do
      case "$line" in "#"*|"") continue ;; esac
      qemu_serial_send "$line"; sleep "${DEBUG_GAP:-10}"
    done <"$DEBUG_CMDS"
  ) &
fi
t1="$(date +%s)"
every="${SHOT_EVERY:-15}" max="${SHOT_MAX:-900}"
read -r -a steps <<<"${PLAN:-}"
si=0 next_at=-1
if [ "${#steps[@]}" -gt 0 ]; then next_at="${steps[0]%%:*}"; fi
n=0
while [ $(($(date +%s) - t1)) -lt "$max" ]; do
  kill -0 "$_QEMU_PID" 2>/dev/null || { echo "install-screenshot: qemu exited"; break; }
  el=$(($(date +%s) - t1))
  if [ "$next_at" -ge 0 ] && [ "$el" -ge "$next_at" ]; then
    act="${steps[$si]#*:}"
    echo "install-screenshot: step $si at ${el}s: $act"
    case "$act" in
      click@*) xy="${act#click@}"; qemu_click "${xy%,*}" "${xy#*,}" "$W" "$H" ;;
      *) keys "$act" ;;
    esac
    sleep 3
    shot "step$si"
    si=$((si + 1))
    if [ "$si" -lt "${#steps[@]}" ]; then next_at=$((el + ${steps[$si]%%:*})); else next_at=-1; fi
    continue
  fi
  sleep "$every"
  shot wait
  n=$((n + 1))
done
echo "install-screenshot: $n timed screenshots in $OUT"
