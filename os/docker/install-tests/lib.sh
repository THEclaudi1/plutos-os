#!/usr/bin/env bash
# Shared helpers for the installer disk tests (sourced; defines functions only).
# Build role, --privileged. Loop images only: every function refuses anything that is not
# a /dev/loop device made here from a plain file under $IT_WORK.
HERE_IT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OSDIR="$(cd "$HERE_IT/../.." && pwd)"
IT_WORK="${IT_WORK:-/src/os/target/install-tests}"
HARNESS="${HARNESS:-/src/os/target/debug/install-disk-harness}"
FREE_MB="${FREE_MB:-41984}"        # 41 GiB: more than MIN_LINUX_MB (40 GiB)
LINUX_MB=40960
IT_FAILS=0
IT_LOOP=""
export IT_PASS="correct-horse-it-fixture-Q7!"   # throwaway fixture, never a real secret

ok() { echo "$1: ok${2:+ ($2)}"; }
bad() { echo "FAIL $1: $2"; IT_FAILS=$((IT_FAILS + 1)); }
eq() { # NAME A B
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "differs"; fi
}

it_loop_nodes() {
  local i
  [ -e /dev/loop-control ] || mknod -m660 /dev/loop-control c 10 237 2>/dev/null || true
  for i in $(seq 0 31); do [ -e "/dev/loop$i" ] || mknod -m660 "/dev/loop$i" b 7 "$i" 2>/dev/null || true; done
}

# it_setup NAME [FREE_MB]: makes the Windows-like image, attaches it with partition scan,
# mounts its ESP at $W/esp. Sets W, IMG, IT_LOOP.
it_setup() {
  local name="$1" free="${2:-$FREE_MB}"
  W="$IT_WORK/$name"
  IMG="$W/disk.img"
  it_cleanup_one "$W"
  mkdir -p "$W/esp" "$W/target"
  bash "$OSDIR/docker/make-windows-like-disk.sh" --free-mb "$free" "$IMG" >/dev/null || { bad "$name" "image not made"; return 1; }
  it_loop_nodes
  IT_LOOP="$(losetup -f --show -P "$IMG")" || { bad "$name" "no loop device"; return 1; }
  case "$IT_LOOP" in /dev/loop*) ;; *) bad "$name" "not a loop device"; return 1 ;; esac
  sleep 1
  bash "$HERE_IT/mknod-parts.sh" "$IT_LOOP"
  [ -b "${IT_LOOP}p1" ] || { bad "$name" "the kernel made no partition nodes for the loop device (no partscan)"; return 1; }
  mount "${IT_LOOP}p1" "$W/esp" || { bad "$name" "ESP not mounted"; return 1; }
  # shellcheck disable=SC2034 # read by the t_*.sh files that source this
  RUNARGS=(--size-mb "$(($(stat -c %s "$IMG") / 1048576))" --windows-node "$(basename "$IT_LOOP")p2" --linux-mb "$LINUX_MB")
}

it_cleanup_one() {
  local w="$1" l
  [ -d "$w" ] || return 0
  umount -R "$w/target" 2>/dev/null || umount -R -l "$w/target" 2>/dev/null || true
  umount "$w/target.top" 2>/dev/null || true
  umount "$w/esp" 2>/dev/null || true
  cryptsetup close pikko-root 2>/dev/null || true
  for l in $(losetup -j "$w/disk.img" -O NAME -n 2>/dev/null); do losetup -d "$l" 2>/dev/null || true; done
  rm -rf "$w"
}

it_cleanup() {
  [ -n "${W:-}" ] && it_cleanup_one "$W"
}

part_sha() { sha256sum "${IT_LOOP}p$1" | cut -d' ' -f1; }
esp_win_sha() { (cd "$W/esp" && find EFI/Microsoft -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1); }
# The entries of the partitions that were on the disk before (p1..p3), as sfdisk -d prints them.
old_entries() { sfdisk -d "$IT_LOOP" | grep -E "^${IT_LOOP}p[123] :" | sed "s#$IT_LOOP#DISK#"; }
table() { sfdisk -d "$IT_LOOP" | sed "s#$IT_LOOP#DISK#"; }

# harness ARGS... : runs the harness on the current image with the test settle steps.
harness() {
  local cmd="$1"
  shift
  "$HARNESS" "$cmd" --disk "$IT_LOOP" --esp "$W/esp" --target "$W/target" \
    --settle "partx -a $IT_LOOP" --settle "bash $HERE_IT/mknod-parts.sh $IT_LOOP" "$@"
}

it_done() {
  if [ "$IT_FAILS" = 0 ]; then echo "== $1: all ok"; return 0; fi
  echo "== $1: $IT_FAILS failed"; return 1
}
