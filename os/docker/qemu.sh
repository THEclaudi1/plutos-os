#!/usr/bin/env bash
# QEMU helpers for the run role. Source this file; it defines functions only.
#   qemu_disk_new PATH SIZE
#   qemu_start --name N [--iso P] [--disk P]... [--uefi|--bios] [--secureboot] [--mem MB]
#              [--usb-disk P] [--scsi-disk P] [--nvme-disk P] [--smbios S] [--stick-disk P]
#              [--kernel P] [--initrd P] [--append S]
#   qemu_serial_wait PATTERN TIMEOUT_S     qemu_serial_send TEXT
#   qemu_screenshot PNG                    qemu_click X Y W H    qemu_hard_kill
#   qemu_usb_remove ID (also removes a --stick-disk: id stick0)     qemu_stop
#   --stick-disk P: a virtio disk behind a PCIe root port, hot-unpluggable with
#   `qemu_usb_remove stick0`; for guests whose kernel has no usb-storage driver (Task 29).
# TCG always; KVM only if QEMU_ALLOW_KVM=1 and /dev/kvm exists. No display. QEMU_SMP
# (default 1) sets the CPU count; QEMU_USB_SNAPSHOT=1 keeps --usb-disk files unchanged
# (writes go to a temporary overlay). The
# serial console is logged to $QEMU_OUT/serial-<name>.log (and takes input on a socket).

# Real names in the Ubuntu 26.04 ovmf package (checked by selftest.sh).
OVMF_CODE="${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}"
OVMF_CODE_SB="${OVMF_CODE_SB:-/usr/share/OVMF/OVMF_CODE_4M.secboot.fd}"
OVMF_VARS="${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}"
OVMF_VARS_SB="${OVMF_VARS_SB:-/usr/share/OVMF/OVMF_VARS_4M.ms.fd}"

QEMU_OUT="${QEMU_OUT:-/work/qemu}"
_QEMU_PID=""
_QEMU_NAME=""

_qemu_sock() { echo "$QEMU_OUT/$_QEMU_NAME.$1.sock"; }
_qemu_serial_log() { echo "$QEMU_OUT/serial-$_QEMU_NAME.log"; }

qemu_disk_new() { # PATH SIZE
  [ "$#" -eq 2 ] || { echo "usage: qemu_disk_new PATH SIZE" >&2; return 2; }
  truncate -s "$2" "$1"
}

# One QMP command; prints the reply lines.
_qmp() { # JSON
  {
    printf '{"execute":"qmp_capabilities"}\n'
    printf '%s\n' "$1"
    sleep 1
  } | socat -t 3 - "UNIX-CONNECT:$(_qemu_sock qmp)" 2>/dev/null
}

qemu_start() {
  local name="" iso="" uefi=0 bios=0 sb=0 mem=2048 kernel="" initrd="" append=""
  local disks=() usbs=() scsis=() nvmes=() smbios=() sticks=()
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --name) name="$2"; shift 2 ;;
      --iso) iso="$2"; shift 2 ;;
      --disk) disks+=("$2"); shift 2 ;;
      --usb-disk) usbs+=("$2"); shift 2 ;;
      --scsi-disk) scsis+=("$2"); shift 2 ;;
      --nvme-disk) nvmes+=("$2"); shift 2 ;;
      --smbios) smbios+=("$2"); shift 2 ;;
      --stick-disk) sticks+=("$2"); shift 2 ;;
      --uefi) uefi=1; shift ;;
      --bios) bios=1; shift ;;
      --secureboot) sb=1; uefi=1; shift ;;
      --mem) mem="$2"; shift 2 ;;
      --kernel) kernel="$2"; shift 2 ;;
      --initrd) initrd="$2"; shift 2 ;;
      --append) append="$2"; shift 2 ;;
      *) echo "qemu_start: unknown option $1" >&2; return 2 ;;
    esac
  done
  [ -n "$name" ] || { echo "qemu_start: --name is required" >&2; return 2; }
  [ "$uefi$bios" != 11 ] || { echo "qemu_start: --uefi and --bios conflict" >&2; return 2; }
  [ -z "$_QEMU_PID" ] || { echo "qemu_start: $_QEMU_NAME is still running" >&2; return 1; }
  _QEMU_NAME="$name"
  mkdir -p "$QEMU_OUT"
  rm -f "$(_qemu_sock qmp)" "$(_qemu_sock serial)"
  : >"$(_qemu_serial_log)"

  local accel=(-accel tcg) machine=q35
  [ "$sb" = 1 ] && machine=q35,smm=on
  if [ "${QEMU_ALLOW_KVM:-0}" = 1 ] && [ -e /dev/kvm ]; then accel=(-accel kvm); fi
  local args=(-name "$name" -machine "$machine" "${accel[@]}" -cpu max -m "$mem" -smp "${QEMU_SMP:-1}"
    -display none -monitor none -no-reboot
    -qmp "unix:$(_qemu_sock qmp),server=on,wait=off"
    -chardev "socket,id=ser0,path=$(_qemu_sock serial),server=on,wait=off,logfile=$(_qemu_serial_log)"
    -serial chardev:ser0
    -pidfile "$QEMU_OUT/$name.pid")
  # No -no-reboot for guests that must reboot during installs.
  if [ "${QEMU_ALLOW_REBOOT:-0}" = 1 ]; then
    local i
    for i in "${!args[@]}"; do [ "${args[$i]}" = -no-reboot ] && unset 'args[i]'; done
  fi

  if [ "$uefi" = 1 ]; then
    local code="$OVMF_CODE" vars_src="$OVMF_VARS"
    if [ "$sb" = 1 ]; then code="$OVMF_CODE_SB"; vars_src="$OVMF_VARS_SB"; fi
    local vars="$QEMU_OUT/$name.OVMF_VARS.fd"
    [ -e "$vars" ] || cp "$vars_src" "$vars"
    args+=(-drive "if=pflash,format=raw,unit=0,readonly=on,file=$code"
      -drive "if=pflash,format=raw,unit=1,file=$vars")
    if [ "$sb" = 1 ]; then args+=(-global "driver=cfi.pflash01,property=secure,value=on"); fi
  fi
  local n=0 d
  [ -z "$iso" ] || args+=(-drive "if=none,id=cd0,media=cdrom,readonly=on,format=raw,file=$iso" -device "ide-cd,drive=cd0,bootindex=1")
  for d in ${disks[@]+"${disks[@]}"}; do
    args+=(-drive "if=none,id=hd$n,format=raw,file=$d" -device "virtio-blk-pci,drive=hd$n")
    n=$((n + 1))
  done
  n=0
  if [ "${#scsis[@]}" -gt 0 ]; then args+=(-device "virtio-scsi-pci,id=scsi0"); fi
  for d in ${scsis[@]+"${scsis[@]}"}; do
    args+=(-drive "if=none,id=sd$n,format=raw,file=$d" -device "scsi-hd,drive=sd$n,bus=scsi0.0")
    n=$((n + 1))
  done
  n=0
  for d in ${nvmes[@]+"${nvmes[@]}"}; do
    args+=(-drive "if=none,id=nv$n,format=raw,file=$d" -device "nvme,drive=nv$n,serial=pikkonvme$n")
    n=$((n + 1))
  done
  n=0
  for d in ${sticks[@]+"${sticks[@]}"}; do
    args+=(-device "pcie-root-port,id=rpstick$n,chassis=$((n + 1)),slot=$((n + 1))"
      -drive "if=none,id=stk$n,format=raw,file=$d" -device "virtio-blk-pci,bus=rpstick$n,drive=stk$n,id=stick$n")
    n=$((n + 1))
  done
  for d in ${smbios[@]+"${smbios[@]}"}; do args+=(-smbios "$d"); done
  n=0
  if [ "${#usbs[@]}" -gt 0 ]; then args+=(-device "qemu-xhci,id=xhci"); fi
  for d in ${usbs[@]+"${usbs[@]}"}; do
    local snap=""
    [ "${QEMU_USB_SNAPSHOT:-0}" = 1 ] && snap=",snapshot=on"
    args+=(-drive "if=none,id=usbd$n,format=raw,file=$d$snap" -device "usb-storage,bus=xhci.0,drive=usbd$n,id=usb$n")
    n=$((n + 1))
  done
  # QEMU_TABLET=1: a pointer the test can click with (qemu_click).
  if [ "${QEMU_TABLET:-0}" = 1 ]; then
    args+=(-device "qemu-xhci,id=xhcitab" -device "usb-tablet,bus=xhcitab.0")
  fi
  [ -z "$kernel" ] || args+=(-kernel "$kernel")
  [ -z "$initrd" ] || args+=(-initrd "$initrd")
  [ -z "$append" ] || args+=(-append "$append")

  qemu-system-x86_64 "${args[@]}" >"$QEMU_OUT/$name.stderr" 2>&1 &
  _QEMU_PID=$!
  local t=0
  while [ ! -S "$(_qemu_sock qmp)" ]; do
    kill -0 "$_QEMU_PID" 2>/dev/null || { echo "qemu_start: qemu exited early:" >&2; cat "$QEMU_OUT/$name.stderr" >&2; _QEMU_PID=""; return 1; }
    sleep 0.2
    t=$((t + 1))
    [ "$t" -lt 100 ] || { echo "qemu_start: no QMP socket after 20 s" >&2; return 1; }
  done
}

qemu_serial_wait() { # PATTERN TIMEOUT_S
  local pattern="$1" timeout="$2" end
  end=$(($(date +%s) + timeout))
  while :; do
    if grep -aq -- "$pattern" "$(_qemu_serial_log)" 2>/dev/null; then return 0; fi
    if [ -n "$_QEMU_PID" ] && ! kill -0 "$_QEMU_PID" 2>/dev/null; then
      grep -aq -- "$pattern" "$(_qemu_serial_log)" 2>/dev/null && return 0
      echo "qemu_serial_wait: qemu exited before '$pattern'" >&2
      return 1
    fi
    if [ "$(date +%s)" -ge "$end" ]; then
      echo "qemu_serial_wait: timeout after ${timeout}s waiting for '$pattern'" >&2
      return 1
    fi
    sleep 0.5
  done
}

qemu_serial_send() { # TEXT
  printf '%s\n' "$1" | socat -t 1 - "UNIX-CONNECT:$(_qemu_sock serial)"
}

qemu_screenshot() { # PNG
  local out="$1"
  rm -f "$out"
  _qmp "{\"execute\":\"screendump\",\"arguments\":{\"filename\":\"$out\",\"format\":\"png\"}}" >/dev/null
  local t=0
  while [ ! -s "$out" ] && [ "$t" -lt 20 ]; do sleep 0.25; t=$((t + 1)); done
  [ -s "$out" ]
}

# A left click at X,Y of a W by H screen (needs QEMU_TABLET=1 at qemu_start).
qemu_click() { # X Y W H
  local ax=$(($1 * 32767 / $3)) ay=$(($2 * 32767 / $4))
  _qmp "{\"execute\":\"input-send-event\",\"arguments\":{\"events\":[{\"type\":\"abs\",\"data\":{\"axis\":\"x\",\"value\":$ax}},{\"type\":\"abs\",\"data\":{\"axis\":\"y\",\"value\":$ay}}]}}" >/dev/null
  _qmp '{"execute":"input-send-event","arguments":{"events":[{"type":"btn","data":{"down":true,"button":"left"}}]}}' >/dev/null
  _qmp '{"execute":"input-send-event","arguments":{"events":[{"type":"btn","data":{"down":false,"button":"left"}}]}}' >/dev/null
}

qemu_hard_kill() { # power cut
  [ -n "$_QEMU_PID" ] || return 0
  kill -9 "$_QEMU_PID" 2>/dev/null || true
  wait "$_QEMU_PID" 2>/dev/null || true
  _QEMU_PID=""
}

qemu_usb_remove() { # ID
  _qmp "{\"execute\":\"device_del\",\"arguments\":{\"id\":\"$1\"}}" >/dev/null
}

qemu_stop() { # clean quit, then kill if it lingers
  [ -n "$_QEMU_PID" ] || return 0
  _qmp '{"execute":"quit"}' >/dev/null || true
  local t=0
  while kill -0 "$_QEMU_PID" 2>/dev/null && [ "$t" -lt 20 ]; do sleep 0.25; t=$((t + 1)); done
  qemu_hard_kill
}
