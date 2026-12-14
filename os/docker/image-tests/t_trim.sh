#!/usr/bin/env bash
# Image tests, trim steps (plan Task 17; build role; run.sh sets IMG_*).
#   trim_steps_apply_in_order_and_report_savings
# The order is pre-agreed (trim-steps.list). Checks: the list names the four steps in
# order with Task 3's measured saving; --trim-plan K picks steps 1..K; step 2 on a
# synthetic root removes docs, man, info and non-English locales (keeping copyright
# files) and writes the dpkg path-exclude; --trim-report measures each step on the
# floor rootfs (read-only) and prints it beside Task 3's number.
# No pipefail: checks pipe into "grep -q", which may close the pipe early (SIGPIPE).
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
OS="$(cd "$HERE/../.." && pwd)"
# shellcheck source=os/docker/image-tests/lib.sh
. "$HERE/lib.sh"
B="$OS/image/build-iso.sh"

trim_steps_apply_in_order_and_report_savings() {
  local t=trim_steps_apply_in_order_and_report_savings want got k r rep n
  want="1 squashfs-tuning 8003584
2 exclude-docs-man-locales 112168960
3 kernel-generic-not-hwe 112427008
4 drop-fwupd 55349248"
  got="$(sed 's/#.*//' "$OS/image/trim-steps.list" | awk 'NF { print $1, $2, $3 }')"
  [ "$got" = "$want" ] || { bad $t "trim-steps.list is not the agreed order: $got"; return; }
  for k in 0 1 2 3 4; do
    got="$(bash "$B" --trim-plan "$k" | tr '\n' ' ')"
    want="$(echo "squashfs-tuning exclude-docs-man-locales kernel-generic-not-hwe drop-fwupd" | cut -d' ' -f"1-$k" 2>/dev/null)"
    [ "$k" = 0 ] && want=""
    [ "$got" = "${want:+$want }" ] || { bad $t "--trim-plan $k gave '$got'"; return; }
  done
  bash "$B" --trim-plan 5 >/dev/null 2>&1 && { bad $t "--trim-plan 5 was accepted"; return; }
  # Step 2 on a synthetic root.
  r="$IMG_WORK/trim-root"
  rm -rf "$r"
  mkdir -p "$r"/usr/share/{doc/foo,man/man1,info,locale/fr/LC_MESSAGES,locale/en_GB/LC_MESSAGES,locale/en/LC_MESSAGES} "$r/etc/dpkg/dpkg.cfg.d"
  echo x >"$r/usr/share/doc/foo/README"
  echo c >"$r/usr/share/doc/foo/copyright"
  echo m >"$r/usr/share/man/man1/foo.1.gz"
  echo i >"$r/usr/share/info/foo.info.gz"
  echo f >"$r/usr/share/locale/fr/LC_MESSAGES/foo.mo"
  echo g >"$r/usr/share/locale/en_GB/LC_MESSAGES/foo.mo"
  echo e >"$r/usr/share/locale/en/LC_MESSAGES/foo.mo"
  echo a >"$r/usr/share/locale/locale.alias"
  bash "$B" --trim-apply-step exclude-docs-man-locales "$r" >/dev/null || { bad $t "step 2 failed on a synthetic root"; return; }
  [ ! -e "$r/usr/share/doc/foo/README" ] && [ -e "$r/usr/share/doc/foo/copyright" ] &&
    [ ! -e "$r/usr/share/man/man1/foo.1.gz" ] && [ ! -e "$r/usr/share/info/foo.info.gz" ] &&
    [ ! -e "$r/usr/share/locale/fr/LC_MESSAGES/foo.mo" ] && [ -e "$r/usr/share/locale/en_GB/LC_MESSAGES/foo.mo" ] &&
    [ -e "$r/usr/share/locale/en/LC_MESSAGES/foo.mo" ] && [ -e "$r/usr/share/locale/locale.alias" ] ||
    { bad $t "step 2 removed the wrong files: $(cd "$r" && find usr -type f | tr '\n' ' ')"; return; }
  grep -q '^path-exclude=/usr/share/doc/\*' "$r"/etc/dpkg/dpkg.cfg.d/* && grep -q '^path-include=/usr/share/doc/\*/copyright' "$r"/etc/dpkg/dpkg.cfg.d/* ||
    { bad $t "step 2 wrote no dpkg path-exclude"; return; }
  rm -rf "$r"
  # Measured on the floor rootfs, read-only.
  need_root || { bad $t "no rootfs to measure"; return; }
  rep="$(bash "$B" --trim-report "$IMG_ROOT")" || { bad $t "--trim-report failed: $rep"; return; }
  echo "$rep" | sed 's/^/  /'
  n="$(echo "$rep" | awk '/^TRIM [1-4] / { print $3 }' | tr '\n' ' ')"
  [ "$n" = "squashfs-tuning exclude-docs-man-locales kernel-generic-not-hwe drop-fwupd " ] || { bad $t "report order is '$n'"; return; }
  echo "$rep" | awk '/^TRIM [1-4] / && $0 !~ /task3_saved=[0-9]+ / { exit 1 }' || { bad $t "a step has no Task 3 number"; return; }
  echo "$rep" | awk '/^TRIM [1-4] / && $0 !~ /here=/ { exit 1 }' || { bad $t "a step has no measurement here"; return; }
  ok $t
}

trim_steps_apply_in_order_and_report_savings
img_done t_trim
