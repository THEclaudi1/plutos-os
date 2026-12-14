#!/usr/bin/env bash
# TEMPORARY (live preview): static checks of a built preview ISO; the boot that proves
# the computer's disks stay untouched is t_untouched.sh.
#   os/docker/os-run.sh --privileged bash os/image/preview/t_preview.sh /work/iso/pikko-os-V-amd64.iso
#   ... t_preview.sh --initrd-dir DIR --grub FILE   (checks an unpacked initrd and a grub.cfg)
# Checks:
#   initrd_runs_no_swapon          no script in the initrd's casper-bottom ORDER calls swapon
#   initrd_never_scans_other_disks casper.conf in the initrd sets LIVEMEDIA_TIMEOUT past casper's
#                                  60 s wait, so casper never scans the computer's disks for its
#                                  medium; it only looks at the live-media= device
#   grub_lines_pin_the_medium      every boot line has live-media=/dev/disk/by-label/<volume>,
#                                  systemd.swap=0 and noresume
#   greetd_autologin_is_live_only  the image's /etc/greetd/config.toml has no initial_session;
#                                  a casper-bottom hook writes it on live boots only
# No pipefail: checks pipe into "grep -q", which may close the pipe early (SIGPIPE).
set -u
FAILS=0
ok() { echo "$1: ok${2:+ ($2)}"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }
VOL=PIKKO_OS

initrd_runs_no_swapon() { # DIR
  local t=initrd_runs_no_swapon d="$1" order s path offenders=""
  order="$d/scripts/casper-bottom/ORDER"
  [ -f "$order" ] || { bad $t "no scripts/casper-bottom/ORDER in the initrd"; return; }
  for s in $(sed -n 's|^/scripts/casper-bottom/\([^ ]*\) .*|\1|p' "$order"); do
    path="$d/scripts/casper-bottom/$s"
    [ -f "$path" ] || { offenders="$offenders $s(listed,missing)"; continue; }
    if grep -Eq '^[^#]*swapon' "$path"; then offenders="$offenders $s"; fi
  done
  # Nothing else in casper-bottom may call swapon either (ORDER is rebuilt from the folder).
  for path in "$d"/scripts/casper-bottom/*; do
    [ "$(basename "$path")" = ORDER ] && continue
    if grep -Eq '^[^#]*swapon' "$path"; then
      case " $offenders " in *" $(basename "$path") "*) ;; *) offenders="$offenders $(basename "$path")" ;; esac
    fi
  done
  [ -z "$offenders" ] || { bad $t "casper-bottom scripts that call swapon:$offenders"; return; }
  ok $t "$(grep -c '^/scripts' "$order") scripts in ORDER"
}

initrd_never_scans_other_disks() { # DIR
  local t=initrd_never_scans_other_disks d="$1" v
  grep -q 'LIVEMEDIA_TIMEOUT' "$d/scripts/casper" || { bad $t "this casper has no LIVEMEDIA_TIMEOUT; check find_livefs again"; return; }
  grep -q '"\$i" -lt 60' "$d/scripts/casper" || { bad $t "casper's wait loop is no longer 60 tries; check the timeout"; return; }
  v="$(sh -c ". '$d/etc/casper.conf' >/dev/null 2>&1; echo \"\${LIVEMEDIA_TIMEOUT:-}\"")"
  [ -n "$v" ] && [ "$v" -ge 60 ] 2>/dev/null || { bad $t "etc/casper.conf in the initrd sets LIVEMEDIA_TIMEOUT='$v' (need >= 60)"; return; }
  ok $t "LIVEMEDIA_TIMEOUT=$v"
}

grub_lines_pin_the_medium() { # GRUB_CFG
  local t=grub_lines_pin_the_medium g="$1" n badl
  n="$(grep -c '^[[:space:]]*linux ' "$g")"
  [ "$n" -ge 1 ] || { bad $t "no boot lines"; return; }
  badl="$(grep '^[[:space:]]*linux ' "$g" | grep -v -- " live-media=/dev/disk/by-label/$VOL " ;
    grep '^[[:space:]]*linux ' "$g" | grep -v -- ' systemd.swap=0 ' ; grep '^[[:space:]]*linux ' "$g" | grep -v -- ' noresume ')"
  [ -z "$badl" ] || { bad $t "lines missing live-media=/dev/disk/by-label/$VOL, systemd.swap=0 or noresume: $badl"; return; }
  ok $t "$n boot lines"
}

greetd_autologin_is_live_only() { # ETC_DIR INITRD_DIR
  local t=greetd_autologin_is_live_only e="$1" d="$2" hook
  [ -f "$e/greetd/config.toml" ] || { bad $t "no /etc/greetd/config.toml in the image"; return; }
  grep -q '^\[initial_session\]' "$e/greetd/config.toml" && { bad $t "the image's own greetd config signs in automatically"; return; }
  hook="$(grep -l 'initial_session' "$d"/scripts/casper-bottom/* 2>/dev/null | head -n 1)"
  [ -n "$hook" ] || { bad $t "no casper-bottom hook writes the live sign-in"; return; }
  grep -q "/scripts/casper-bottom/$(basename "$hook") " "$d/scripts/casper-bottom/ORDER" || { bad $t "$(basename "$hook") is not in ORDER"; return; }
  ok $t "$(basename "$hook")"
}

unpack_initrd() { # INITRD DIR
  if ! command -v unmkinitramfs >/dev/null; then
    apt-get -qq update >/dev/null 2>&1
    apt-get -qq install -y --no-install-recommends initramfs-tools-core zstd cpio >/dev/null 2>&1
  fi
  rm -rf "$2"
  mkdir -p "$2"
  unmkinitramfs "$1" "$2" >/dev/null 2>&1 || return 1
  # Early microcode archives unpack into early*/ and the rest into main/ on some versions.
  [ -d "$2/main" ] && { cp -a "$2/main/." "$2/"; rm -rf "$2/main"; }
  return 0
}

if [ "${1:-}" = --initrd-dir ]; then
  [ "$#" -eq 4 ] && [ "$3" = --grub ] || { echo "usage: t_preview.sh --initrd-dir DIR --grub FILE" >&2; exit 2; }
  initrd_runs_no_swapon "$2"
  initrd_never_scans_other_disks "$2"
  grub_lines_pin_the_medium "$4"
else
  ISO="${1:?usage: t_preview.sh ISO}"
  W="$(mktemp -d /src/os/target/t-preview.XXXXXX)"
  trap 'rm -rf "$W"' EXIT
  osirrox -indev "$ISO" -extract /casper/initrd "$W/initrd" -extract /boot/grub/grub.cfg "$W/grub.cfg" \
    -extract /casper/filesystem.squashfs "$W/sq" >/dev/null 2>&1 || { echo "FAIL: cannot read $ISO"; exit 1; }
  [ "$(xorriso -indev "$ISO" -pvd_info 2>/dev/null | sed -n "s/^Volume Id *: *//p" | tr -d "'")" = "$VOL" ] || bad volume_id "the ISO's volume id is not $VOL"
  unpack_initrd "$W/initrd" "$W/i" || { echo "FAIL: cannot unpack the initrd"; exit 1; }
  unsquashfs -q -n -d "$W/r" "$W/sq" etc/greetd >/dev/null 2>&1
  initrd_runs_no_swapon "$W/i"
  initrd_never_scans_other_disks "$W/i"
  grub_lines_pin_the_medium "$W/grub.cfg"
  greetd_autologin_is_live_only "$W/r/etc" "$W/i"
fi
if [ "$FAILS" = 0 ]; then echo "PREVIEW CHECKS OK"; else echo "PREVIEW CHECKS FAILED ($FAILS)"; exit 1; fi
