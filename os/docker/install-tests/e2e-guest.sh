#!/bin/bash
# The test driver that runs INSIDE the live ISO for os/docker/install-tests/t_e2e.sh (plan Task 31).
# It is never part of the image: t_e2e.sh hands it in as an SMBIOS credential (gzip, binary) with a
# one-unit systemd unit, exactly like image-tests/t_live_untouched.sh does. It is the test hook:
# it plays the part of the Calamares job shim (same fixed argv, one JSON document on stdin) and
# prints marker lines on the serial console for the host to read. Throwaway password only.
#
# Kernel command line arguments (added by the host):
#   pikko_e2e=bios|nofree|install     what to do
#   pikko_e2e_cut=none|partitions|copy|bootloader    power-cut point of an install (a PATH shim
#       or a journal watcher stops the install there and prints PIKKO E2E CUTPOINT; the host then
#       pulls the power with qemu_hard_kill)
#   pikko_e2e_resume=1                a boot after a power cut: Resume
# The account password is read from the credential file pikko.e2e.password, only ever by the
# python helper below (never argv, never an environment variable) and handed over on stdin.
set -u
set -m

CMD="$(cat /proc/cmdline)"
arg() { sed -n "s/.* $1=\([^ ]*\).*/\1/p" <<<" $CMD"; }
SCEN="$(arg pikko_e2e)"
CUT="$(arg pikko_e2e_cut)"
RESUME="$(arg pikko_e2e_resume)"
PWF=/run/credentials/@system/pikko.e2e.password
E=/run/pikko-e2e
mkdir -p "$E"
STAGES="Checks SavePtable CreatePartitions Format MountTarget CopySystem Configure Bootloader Finish"

# A getty hangs up the tty when it starts: write only after the serial getty is up.
i=0
while ! systemctl is-active --quiet serial-getty@ttyS0.service && [ "$i" -lt 90 ]; do sleep 1; i=$((i + 1)); done
sleep 3
exec >/dev/console 2>&1
say() { echo "PIKKO E2E $*"; }
say "START scen=$SCEN cut=${CUT:-none} resume=${RESUME:-0} efi=$([ -d /sys/firmware/efi ] && echo present || echo absent)"
say "MEDIUM $(grep ' /cdrom ' /proc/mounts | cut -d' ' -f1,3) blocks=$(ls /sys/class/block | tr '\n' ' ')"

# The live session's wired network, as a person would get it: NetworkManager brings the
# Ethernet up by itself (QEMU's default NIC, DHCP from its user network) and names resolve.
# "_gateway" is answered by systemd-resolved itself, so the check needs no internet.
net_state() { nmcli -t -f TYPE,STATE device 2>/dev/null | grep '^ethernet:' | head -n 1; }
i=0
while [ "$(net_state)" != "ethernet:connected" ] && [ "$i" -lt 90 ]; do sleep 1; i=$((i + 1)); done
say "BT service=$(systemctl is-enabled bluetooth.service 2>/dev/null) bluez=$(command -v bluetoothctl >/dev/null && echo yes || echo no) hwcheck=$(pikko-hwcheck --json 2>/dev/null | python3 -c 'import json,sys
for p in json.load(sys.stdin):
    if str(p.get("part", "")).lower() == "bluetooth": print(p.get("words", "").replace(" ", "_"))' 2>/dev/null)"
say "NET eth=$(net_state || true) ip4=$(ip -4 -o addr show scope global | awk '{print $4}' | head -n 1) resolved=$(systemctl is-active systemd-resolved 2>/dev/null) resolvconf=$([ -e /etc/resolv.conf ] && echo ok || echo dangling) gateway=$(getent ahostsv4 _gateway | awk '{print $1}' | head -n 1) external=$(timeout 10 getent hosts ubuntu.com >/dev/null && echo yes || echo no)"

finish() { # poweroff after unmounting what we mounted
  findmnt -rn -o TARGET | grep -E '^/(target|run/pikko-install)' | sort -r | while read -r m; do umount "$m" 2>/dev/null; done
  sync
  say "DONE $SCEN"
  systemctl poweroff
  sleep 600
}

jget() { # PYEXPR  (reads JSON on stdin as j)
  python3 -c "import json,sys
j=json.load(sys.stdin)
print($1)" 2>/dev/null
}

DISK="$(pikko-install check --json | jget '(j.get("disk") or {}).get("id","")')"
DNAME="$(pikko-install check --json | jget '(j.get("disk") or {}).get("name","")')"
say "DISK id=${DISK:-none}"
[ -n "$DISK" ] || { say "FAIL no disk chosen"; finish; }

payload() { # MODE WITH_PASSWORD(1|0): the Calamares job's document, secrets only when asked
  E2E_MODE="$1" E2E_WITH="$2" E2E_DISK="$DISK" E2E_DNAME="$DNAME" python3 - "$PWF" <<'PY'
import json, os, sys
secrets = {}
if os.environ["E2E_WITH"] == "1":
    secrets["account_password"] = open(sys.argv[1]).read().strip()
mode = os.environ["E2E_MODE"]
print(json.dumps({
    "mode": mode, "linux_mb": 40960, "disk_id": os.environ["E2E_DISK"],
    "typed_name": os.environ["E2E_DNAME"] if mode == "replace" else "",
    "answers": {"locale": "en_US.UTF-8", "keyboard": "us", "timezone": "UTC",
                "hostname": "pikko-e2e", "login": "e2e", "full_name": "E2E Tester",
                "picture": None, "encrypt": False},
    "secrets": secrets}))
PY
}

RC=0
LINE=""
stage_run() { # STAGE MODE WITH_PASSWORD
  local p
  p="$(payload "$2" "$3")"
  LINE="$(printf '%s' "$p" | pikko-install stage "$1" 2>"$E/err-$1")"
  RC=$?
  say "STAGE $1 rc=$RC"
  say "LINE $LINE"
  # Which journal the next stage will read, and what it lists as done (no answers or secrets).
  say "JOURNAL after $1: $(python3 - 2>&1 <<'J'
import json, os
for p in ("/run/pikko-install/esp/EFI/pikko-install/journal.json", "/run/pikko-install/journal.json"):
    try:
        j = json.load(open(p))
        print(p, "done=" + ",".join(j.get("done") or ["none"]), "current=" + str(j.get("current")), end="; ")
    except FileNotFoundError:
        pass
    except Exception as e:
        print(p, "unreadable", type(e).__name__, end="; ")
J
) esp=$(findmnt -n -o SOURCE,OPTIONS /run/pikko-install/esp 2>/dev/null | tr '\n' '|')"
  if [ "$RC" != 0 ] && [ "$RC" != 22 ]; then
    { head -c 1500 "$E/err-$1"; grep -E 'pikko-install|/dev/sda' /proc/mounts; dmesg | grep -iE 'fat|vfat|sda|i/o error' | tail -n 8; } 2>&1 | sed 's/^/PIKKO E2E DIAGFAIL /'
  fi
}

journal_units() {
  python3 -c '
import json
try:
    j = json.load(open("/run/pikko-install/esp/EFI/pikko-install/journal.json"))
    c = j.get("current")
    print(c[1] if c and c[0] == "CopySystem" else 0)
except Exception:
    print(0)' 2>/dev/null
}

total_copy_mb() {
  unsquashfs -llnumeric /cdrom/casper/filesystem.squashfs 2>/dev/null |
    awk '$1 ~ /^-/ { s += $3 } END { print int(s / 1048576) }'
}

copy_with_cut() { # stage CopySystem, power cut at half of the data
  local total half p pid u
  total="$(total_copy_mb)"
  half=$((total / 2))
  say "COPYPLAN total_mb=$total cut_at_mb=$half"
  p="$(payload beside 1)"
  printf '%s' "$p" | pikko-install stage CopySystem >"$E/copy.out" 2>"$E/copy.err" &
  pid=$!
  while kill -0 "$pid" 2>/dev/null; do
    u="$(journal_units)"
    if [ "${u:-0}" -ge "$half" ]; then
      kill -STOP -- "-$pid" 2>/dev/null || kill -STOP "$pid"
      say "CUTPOINT copy units=$u of=$total"
      sleep 100000
    fi
    sleep 1
  done
  wait "$pid"
  RC=$?
  LINE="$(head -1 "$E/copy.out")"
  say "STAGE CopySystem rc=$RC"
  say "LINE $LINE"
}

run_all() { # WITH_PASSWORD: every stage in the fixed order, stop at the first one that is not 0
  local s
  for s in $STAGES; do
    if [ "$s" = CopySystem ] && [ "$CUT" = copy ] && [ "${RESUME:-0}" != 1 ]; then
      copy_with_cut
    else
      stage_run "$s" beside "$1"
    fi
    [ "$RC" = 0 ] || return "$RC"
  done
  return 0
}

# ------------------------------------------------------------------ bios and nofree
if [ "$SCEN" = bios ]; then
  pikko-install check --json | sed 's/^/PIKKO E2E CHECK /'
  for m in beside replace advanced; do
    stage_run Checks "$m" 0
    say "MODE $m rc=$RC"
  done
  say "JOURNAL-IN-RUN $([ -e /run/pikko-install/journal.json ] && echo yes || echo no)"
  finish
  exit 0
fi

if [ "$SCEN" = nofree ]; then
  pikko-install check --json | sed 's/^/PIKKO E2E CHECK /'
  stage_run Checks beside 0
  say "MODE beside rc=$RC"
  # Replace is the way forward: the planner accepts it (the journal is only kept in memory).
  stage_run Checks replace 0
  say "MODE replace rc=$RC"
  finish
  exit 0
fi

[ "$SCEN" = install ] || { say "FAIL unknown scenario"; finish; }

# ------------------------------------------------------------------ an install
# What Windows' own setup leaves in the firmware: an entry for its boot manager (the loader file is
# already on the ESP of the Windows-like disk). Made once; the variable store lives on between boots.
if ! efibootmgr 2>/dev/null | grep -qi 'Windows Boot Manager'; then
  efibootmgr -c -d "/dev/$DISK" -p 1 -L "Windows Boot Manager" -l '\EFI\Microsoft\Boot\bootmgfw.efi' >/dev/null 2>&1
fi

if [ "${RESUME:-0}" = 1 ]; then
  # diagnostics for a Resume that does not find its journal (read-only probe of the ESP)
  { mkdir -p /run/e2e-diag && mount -t vfat -o ro,nosuid,nodev,noexec "/dev/${DISK}1" /run/e2e-diag 2>&1 && ls -la /run/e2e-diag/EFI/pikko-install 2>&1; umount /run/e2e-diag 2>&1; dmesg | grep -i -E 'fat|vfat' | tail -n 5; } 2>&1 | sed 's/^/PIKKO E2E DIAG /'
  pikko-install check --json | jget '"CHECK-RESUME done=" + ",".join((j.get("resume") or {}).get("done", ["none"])) + " refusals=" + str(len(j.get("refusals", []))) + " " + json.dumps(j.get("refusals", []))[:300]' | sed 's/^/PIKKO E2E /'
  out="$(pikko-install resume)"
  say "RESUME rc=$? $out"
  case "$CUT" in
    partitions | copy)
      # Configure still has to run: asked without the password it must ask for it (exit 22),
      # because nothing ever stored it. Then it is given again, on stdin, like a fresh Calamares run.
      run_all 0
      say "ASKED-AGAIN rc=$RC"
      ;;
  esac
  run_all 1
else
  case "$CUT" in
    partitions)
      # /run is mounted noexec in the live system, so the shims live in /usr/local/sbin (the live
      # overlay; it is gone with the power cut).
      REAL_SFDISK="$(command -v sfdisk)"
      cat >/usr/local/sbin/sfdisk <<SH
#!/bin/sh
# test shim: after the real sfdisk appended our partitions, stand still (the host pulls the power)
$REAL_SFDISK "\$@"
rc=\$?
case " \$* " in
  *" --append "*) if [ "\$rc" = 0 ]; then echo "PIKKO E2E CUTPOINT partitions" >/dev/console; sleep 100000; fi ;;
esac
exit "\$rc"
SH
      chmod +x /usr/local/sbin/sfdisk
      export PATH="/usr/local/sbin:$PATH"
      ;;
    bootloader)
      cat >/usr/local/sbin/grub-install <<'SH'
#!/bin/sh
# test shim: the Bootloader stage has started and nothing is installed yet; stand still
echo "PIKKO E2E CUTPOINT bootloader" >/dev/console
sleep 100000
SH
      chmod +x /usr/local/sbin/grub-install
      export PATH="/usr/local/sbin:$PATH"
      ;;
  esac
  run_all 1
fi

if [ "$RC" != 0 ]; then
  say "FAIL stage rc=$RC"
  tail -n 40 /run/pikko-install/esp/EFI/pikko-install/install-log.txt 2>/dev/null | sed 's/^/PIKKO E2E LOG /'
  tail -n 20 "$E"/err-* 2>/dev/null | sed 's/^/PIKKO E2E ERR /'
  finish
  exit 1
fi

# ------------------------------------------------------------------ checks of the finished install
pikko-install verify-boot >"$E/vb.out" 2>&1
say "VERIFYBOOT rc=$? $(head -c 300 "$E/vb.out")"
say "FW windows=$(efibootmgr 2>/dev/null | grep -ci 'Windows Boot Manager') pikko=$(efibootmgr 2>/dev/null | grep -ci pikko)"
say "ESPWIN $(cd /target/boot/efi && find EFI/Microsoft -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)"

# Fingerprint of the new system: names only, per top folder (the parts that must be the same after a
# Resume as after a clean run).
for d in usr etc boot var opt root home srv; do
  h="$(cd /target && find "$d" -xdev \( -path boot/grub/grubenv -o -path 'boot/initrd.img-*.dpkg-bak' -o -path 'var/log/pikko-install*' -o -path var/log -o -path var/cache -o -path var/tmp \) -prune -o -print 2>/dev/null | LC_ALL=C sort | sha256sum | cut -c1-16)"
  n="$(cd /target && find "$d" -xdev \( -path boot/grub/grubenv -o -path 'boot/initrd.img-*.dpkg-bak' -o -path 'var/log/pikko-install*' -o -path var/log -o -path var/cache -o -path var/tmp \) -prune -o -print 2>/dev/null | wc -l)"
  say "TREE $d $h $n"
done

# Diagnostics: the names under /boot (a Resume that differs from the clean run shows here).
(cd /target && find boot -xdev | LC_ALL=C sort) | sed 's/^/PIKKO E2E BOOTLS /'

# R11: no password text anywhere the install or the live session wrote (the pattern comes from the
# credential file, so the password is in no argv).
hits="$(grep -rlaF -f "$PWF" /target/etc /target/var /target/root /target/home /target/boot /target/srv /target/opt /target/tmp \
  /var/log /run/pikko-install /tmp 2>/dev/null | grep -v "^$PWF" | tr '\n' ' ')"
jh="$(journalctl -b --no-pager 2>/dev/null | grep -cF -f "$PWF")"
dh="$(dmesg | grep -cF -f "$PWF")"
say "PWGREP files=[${hits}] journalctl=$jh dmesg=$dh"

# Test-only: a serial console for the menu and the new system, so the host can read them. (A real
# computer has a screen; this edit is not part of the product.)
CFG=/target/boot/grub/grub.cfg
if [ -f "$CFG" ]; then
  { printf 'serial --unit=0 --speed=115200\nterminal_input console serial\nterminal_output console serial\n'
    sed -E 's/^([[:space:]]*linux .*)$/\1 console=ttyS0,115200/' "$CFG"; } >"$E/grub.cfg"
  cat "$E/grub.cfg" >"$CFG"
  say "SERIALMENU ok"
fi
finish
