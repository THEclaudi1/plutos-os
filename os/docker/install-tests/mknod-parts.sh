#!/usr/bin/env bash
# Test settle step (a container has no udev): make /dev nodes for the partitions of a loop
# device from sysfs. Usage: mknod-parts.sh [--fresh] /dev/loopN
# --fresh first removes the old /dev/loopNp* nodes (a rewritten table can renumber them).
set -u
if [ "${1:-}" = --fresh ]; then
  shift
  case "$1" in /dev/loop[0-9]*) rm -f "$1"p[0-9]* ;; *) echo "mknod-parts: not a loop device: $1" >&2; exit 2 ;; esac
fi
b="$(basename "$1")"
for d in /sys/class/block/"$b"p*; do
  [ -e "$d/dev" ] || continue
  n="$(basename "$d")"
  [ -e "/dev/$n" ] && continue
  IFS=: read -r maj min <"$d/dev"
  mknod "/dev/$n" b "$maj" "$min"
done
exit 0
