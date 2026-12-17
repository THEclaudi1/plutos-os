#!/usr/bin/env bash
# Shared helpers for the image tests (sourced, defines functions only).
# The tests read these variables, set by run.sh:
#   IMG_ROOT   the rootfs the floor ISO was squashed from (kept for the tests)
#   IMG_OUT    build-iso.sh's --out directory (ISO, SHA256SUMS, build-info.txt)
#   IMG_SQUASH the squashfs that went into the ISO
#   IMG_DEBS   the SP6 debs from build-debs.sh
#   IMG_STUBS  the stub debs (SP1-5) used by the floor build
#   IMG_WORK   scratch space for the tests
#   IMG_VERSION the version the floor build used

IMG_FAILS=0
ok() { echo "$1: ok${2:+ ($2)}"; }
bad() {
  echo "FAIL $1: $2"
  IMG_FAILS=$((IMG_FAILS + 1))
}
# Every test file ends with: img_done NAME
img_done() {
  if [ "$IMG_FAILS" = 0 ]; then
    echo "== $1: all ok"
    return 0
  fi
  echo "== $1: $IMG_FAILS failed"
  return 1
}

need_root() { [ -n "${IMG_ROOT:-}" ] && [ -d "$IMG_ROOT/etc" ]; }

# Run a command inside a chroot with /proc, /dev and a working resolv.conf, then
# take them away again (never leave /proc or /dev mounted in a tree that may be
# squashed later).
in_chroot() { # ROOT cmd...
  local r="$1" rc=0 had_resolv=0
  shift
  mount -t proc proc "$r/proc"
  mount --rbind /dev "$r/dev"
  mount --make-rslave "$r/dev" 2>/dev/null || true
  if [ -e "$r/etc/resolv.conf" ] || [ -L "$r/etc/resolv.conf" ]; then
    had_resolv=1
    mv "$r/etc/resolv.conf" "$r/etc/resolv.conf.img-tests"
  fi
  cp /etc/resolv.conf "$r/etc/resolv.conf"
  chroot "$r" "$@" || rc=$?
  rm -f "$r/etc/resolv.conf"
  [ "$had_resolv" = 1 ] && mv "$r/etc/resolv.conf.img-tests" "$r/etc/resolv.conf"
  umount -R "$r/dev" 2>/dev/null || umount -l "$r/dev" 2>/dev/null || true
  umount "$r/proc" 2>/dev/null || umount -l "$r/proc" 2>/dev/null || true
  return "$rc"
}

# Names listed in a *.list file (comments and blank lines dropped).
list_names() { sed -e 's/#.*//' -e 's/[[:space:]]*$//' "$@" | awk 'NF { print $1 }'; }

# Package names from the Depends/Recommends lines of a control file, with
# alternatives split, versions and @SUBST@ placeholders dropped.
control_dep_names() {
  awk '/^(Pre-)?Depends:|^Recommends:/ { sub(/^[A-Za-z-]+:[[:space:]]*/, ""); print }' "$1" |
    tr ',|' '\n\n' | sed -e 's/([^)]*)//g' -e 's/\[[^]]*\]//g' -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' |
    grep -v '^@' | grep -v '^\$' | awk 'NF { print $1 }'
}

# A clean Ubuntu root (minbase) for install side effects, made once per run.
clean_root() {
  local r="$IMG_WORK/clean-root"
  if [ ! -e "$r/.img-ready" ]; then
    rm -rf "$r"
    mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
      resolute "$r" http://archive.ubuntu.com/ubuntu >"$IMG_WORK/clean-root.log" 2>&1 || return 1
    : >"$r/etc/machine-id"
    touch "$r/.img-ready"
  fi
  echo "$r"
}
