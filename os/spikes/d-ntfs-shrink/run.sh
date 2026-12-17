#!/usr/bin/env bash
# Spike D: how an interrupted NTFS shrink really behaves (plan Task 2, Review Focus 1).
#
#   os/docker/os-run.sh os/spikes/d-ntfs-shrink/run.sh
#
# Runs in the build role. Image files only: no block device, no loop device, no QEMU, never
# the host. The real "ntfsresize --size" is killed (SIGKILL) at chosen points by counting
# its writes to the image (a tiny LD_PRELOAD counter built here), so a kill point is "the
# Nth write", not a sleep. Nothing here is timing based; output is identical run to run.
#
# Exit status: 0 when the table is complete and no *completed* retry changed a file;
# 1 otherwise (including: a retry that finished but left a file with a different sha256).
set -euo pipefail

# ---- the contract: the results table must carry these keys, all filled in ----
REQUIRED_KEYS=(RESIZE_INTERRUPT_STATES RESIZE_RETRY_SAFE HIBERNATED_PROBE MARKED_FOR_CHECK_RULE)

die() { echo "FAIL: $*" >&2; exit 1; }

[ "${OS_ROLE:-}" = build ] || die "run this through os/docker/os-run.sh (build role); it refuses to run on a host"
WORK="${SPIKE_D_WORK:-/tmp/spike-d}"
case "$WORK" in /tmp/*) ;; *) die "SPIKE_D_WORK must be under /tmp" ;; esac
rm -rf "$WORK"
mkdir -p "$WORK/src"
trap 'rm -rf "$WORK"' EXIT
SHIM="$WORK/wcount.so"

# Never anything but a plain file.
img_ok() { [ -f "$1" ] && [ ! -b "$1" ] && [ ! -L "$1" ] || die "$1 is not a plain image file"; }

RESULTS=""
emit() { RESULTS+="$*"$'\n'; }
require_table() {
  local k missing=0
  for k in "${REQUIRED_KEYS[@]}"; do
    if ! printf '%s\n' "$RESULTS" | grep -q "^${k}[=:]"; then
      echo "FAIL: results table has no $k" >&2
      missing=1
    fi
  done
  return "$missing"
}

# ---- the write counter -------------------------------------------------------
build_shim() {
  cat >"$WORK/wcount.c" <<'C'
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>
/* Counts write/pwrite calls that land on the image named in SHIM_IMAGE. SHIM_LOG appends
   "n fn off len" per call; SHIM_KILL_AT=N makes the process SIGKILL itself just before
   the Nth call, so writes 1..N-1 reached the image and write N did not. */
static long count, kill_at;
static ino_t ino;
static dev_t dev;
static int logfd = -1, armed;
__attribute__((constructor)) static void init(void) {
  struct stat st;
  const char *p = getenv("SHIM_IMAGE");
  if (p && !stat(p, &st)) { ino = st.st_ino; dev = st.st_dev; armed = 1; }
  if (getenv("SHIM_KILL_AT")) kill_at = atol(getenv("SHIM_KILL_AT"));
  if (getenv("SHIM_LOG")) logfd = open(getenv("SHIM_LOG"), O_WRONLY | O_CREAT | O_APPEND, 0644);
}
static void hit(const char *fn, int fd, long off, long len) {
  struct stat st;
  if (!armed || fstat(fd, &st) || st.st_ino != ino || st.st_dev != dev) return;
  count++;
  if (logfd >= 0) dprintf(logfd, "%ld %s off=%ld len=%ld\n", count, fn, off, len);
  if (kill_at && count == kill_at) kill(getpid(), SIGKILL);
}
ssize_t write(int fd, const void *b, size_t n) {
  static ssize_t (*r)(int, const void *, size_t);
  if (!r) r = dlsym(RTLD_NEXT, "write");
  if (armed && fd > 2) hit("write", fd, lseek(fd, 0, SEEK_CUR), n);
  return r(fd, b, n);
}
ssize_t pwrite(int fd, const void *b, size_t n, off_t o) {
  static ssize_t (*r)(int, const void *, size_t, off_t);
  if (!r) r = dlsym(RTLD_NEXT, "pwrite");
  if (armed) hit("pwrite", fd, o, n);
  return r(fd, b, n, o);
}
ssize_t pwrite64(int fd, const void *b, size_t n, off_t o) {
  static ssize_t (*r)(int, const void *, size_t, off_t);
  if (!r) r = dlsym(RTLD_NEXT, "pwrite64");
  if (armed) hit("pwrite64", fd, o, n);
  return r(fd, b, n, o);
}
C
  gcc -shared -fPIC -O1 -o "$SHIM" "$WORK/wcount.c" -ldl
}

# ---- the volume --------------------------------------------------------------
# 2 GiB image. Three 400 MB filler files take the low clusters, the known files land above
# 1.2 GB, then the fillers are truncated to nothing: the used data (~712 MB) fits in 1 GiB
# but sits in the part a 1 GiB shrink must evacuate.
KNOWN=(kbig km1 km2 km3)
for i in $(seq -w 1 30); do KNOWN+=("s$i"); done

gen_source() { # name megabytes-or-bytes mode
  python3 -I - "$1" "$2" "$WORK/src" <<'P'
import random, sys
name, n, d = sys.argv[1], int(sys.argv[2]), sys.argv[3]
rng = random.Random(name)
with open(f"{d}/{name}", "wb") as f:
    left = n
    while left:
        step = min(left, 8_000_000)
        f.write(rng.randbytes(step))
        left -= step
P
}

make_base() {
  local base="$WORK/base.img" n i
  truncate -s 2G "$base"
  mkntfs -F -Q -q -L SPIKED "$base" >/dev/null 2>&1
  for n in F1 F2 F3; do
    truncate -s 400000000 "$WORK/src/$n"
    ntfscp -f "$base" "$WORK/src/$n" "$n" >/dev/null 2>&1
    rm -f "$WORK/src/$n"
  done
  gen_source kbig 400000000
  gen_source km1 100000000
  gen_source km2 100000000
  gen_source km3 100000000
  i=0
  for n in "${KNOWN[@]:4}"; do
    i=$((i + 1))
    gen_source "$n" $((i * 7000 + 1000))
  done
  : >"$WORK/sums"
  for n in "${KNOWN[@]}"; do
    ntfscp -f "$base" "$WORK/src/$n" "$n" >/dev/null 2>&1
    echo "$(sha256sum "$WORK/src/$n" | cut -d' ' -f1)  $n" >>"$WORK/sums"
    rm -f "$WORK/src/$n"
  done
  for n in F1 F2 F3; do
    local ino
    ino="$(ntfsls -l -i "$base" | awk -v n="$n" '$NF==n{print $1}')"
    [ -n "$ino" ] || die "no inode for $n"
    ntfstruncate "$base" "$ino" 0x80 0 >/dev/null 2>&1
  done
  img_ok "$base"
  # the starting volume must be sane and fully readable
  [ "$(verify_files "$base")" = intact ] || die "base image does not read back"
}

# intact | damaged:N | unreadable. ntfscat -f: the "force" form still reads a volume that
# is marked for check, which is exactly the case being measured.
verify_files() {
  local img="$1" bad=0 n want got
  ntfsls -f "$img" >/dev/null 2>&1 || { echo unreadable; return; }
  while read -r want n; do
    got="$(ntfscat -f "$img" "$n" 2>/dev/null | sha256sum | cut -d' ' -f1)"
    [ "$got" = "$want" ] || bad=$((bad + 1))
  done <"$WORK/sums"
  if [ "$bad" = 0 ]; then echo intact; else echo "damaged:$bad"; fi
}

# ---- observing a state -------------------------------------------------------
MARK_RE='scheduled for check|boot into Windows TWICE|is dirty'

observe() { # img target -> sets O_* globals
  local img="$1" target="$2" out rc
  rc=0
  ntfsresize --info -f "$img" >/dev/null 2>&1 || rc=$?
  O_INFO="$rc"
  rc=0
  out="$(ntfsfix -n "$img" 2>&1)" || rc=$?
  O_FIXN="$rc"
  if printf '%s' "$out" | grep -Eqi "$MARK_RE"; then O_FIXN_MARKED=yes; else O_FIXN_MARKED=no; fi
  rc=0
  out="$(ntfsresize --no-action --size "$target" "$img" </dev/null 2>&1)" || rc=$?
  if [ "$rc" = 0 ]; then
    O_RESIZE=ok
  elif printf '%s' "$out" | grep -Eqi "$MARK_RE"; then
    O_RESIZE=refuses_marked
  elif printf '%s' "$out" | grep -Eqi "Opening .* as NTFS failed|Failed to (load|startup)"; then
    O_RESIZE=cannot_open
  else
    O_RESIZE="rc$rc"
  fi
  cp --sparse=always "$img" "$WORK/probe.img"
  rc=0
  ntfs-3g.probe --readwrite "$WORK/probe.img" >/dev/null 2>&1 || rc=$?
  O_PROBE="$rc"
  rm -f "$WORK/probe.img"
  O_FILES="$(verify_files "$img")"
}

row_of() { # label
  printf '  %-34s info_f=%s ntfsfix_n=%s(reports_marked=%s) resize_dry_run=%s probe_rw=%s files=%s' \
    "$1" "$O_INFO" "$O_FIXN" "$O_FIXN_MARKED" "$O_RESIZE" "$O_PROBE" "$O_FILES"
}

kill_resize() { # img n target
  local img="$1" n="$2" target="$3" rc
  img_ok "$img"
  set +e
  ( printf 'y\n' | env SHIM_IMAGE="$img" SHIM_KILL_AT="$n" LD_PRELOAD="$SHIM" \
      ntfsresize --size "$target" "$img" >/dev/null 2>&1 ) 2>/dev/null
  rc=$?
  set -e
  [ "$rc" = 137 ] || die "the kill at write $n did not fire (ntfsresize exited $rc)"
}

openable() { # n target: after a kill before write n, does ntfsresize still open it?
  local img="$WORK/bisect.img"
  cp --sparse=always "$WORK/base.img" "$img"
  kill_resize "$img" "$1" "$2"
  local rc=0
  ntfsresize --info -f "$img" >/dev/null 2>&1 || rc=$?
  rm -f "$img"
  return "$rc"
}

# A completed shrink leaves the image at its old size; the installer then shrinks the partition.
# Simulate that on the image file: the new volume size plus one sector for the backup boot sector.
finish_shrink() { # img
  local img="$1" v
  v="$(ntfsresize --info -f "$img" 2>/dev/null | sed -n 's/^Current volume size: \([0-9]*\) bytes.*/\1/p')"
  [ -n "$v" ] || die "cannot read the volume size of $img"
  truncate -s $((v + 512)) "$img"
}

# One retry on a killed image: a plain "ntfsresize --size", and if it refuses, the forced one.
# Sets R_PLAIN, R_FORCE ("-" = not needed), R_DONE (yes/no) and the post-retry observations.
retry() { # img target
  local img="$1" target="$2" rc
  rc=0
  printf 'y\n' | ntfsresize --size "$target" "$img" >/dev/null 2>&1 || rc=$?
  R_PLAIN="$rc"
  R_FORCE="-"
  R_DONE=no
  if [ "$rc" = 0 ]; then
    R_DONE=yes
  else
    rc=0
    ntfsresize -f --size "$target" "$img" >/dev/null 2>&1 || rc=$?
    R_FORCE="$rc"
    if [ "$rc" = 0 ]; then R_DONE=yes; fi
  fi
  if [ "$R_DONE" = yes ]; then finish_shrink "$img"; fi
}

RETRY_LOSS=0      # a completed retry left a file different: the script then exits 1
RETRY_OK=""
RETRY_UNSAFE=""   # states where a clean completed retry was not possible

run_scenario() { # label target bisect(0|1)
  local label="$1" target="$2" bisect="$3"
  local cal="$WORK/cal.img" log="$WORK/cal.log" W first B brk rc
  rm -f "$log"
  cp --sparse=always "$WORK/base.img" "$cal"
  rc=0
  printf 'y\n' | env SHIM_IMAGE="$cal" SHIM_LOG="$log" LD_PRELOAD="$SHIM" \
    ntfsresize --size "$target" "$cal" >/dev/null 2>&1 || rc=$?
  [ "$rc" = 0 ] || die "calibration shrink to $target failed (rc $rc)"
  finish_shrink "$cal"
  W="$(wc -l <"$log" | tr -d ' ')"
  first="$(awk '$2=="write"{print $1; exit}' "$log")"
  tail -1 "$log" | grep -q ' write off=0 len=512$' || die "the last write is not the boot sector"
  B=$(((first + W) / 2))
  emit "  [$label] shrink to $target: $W writes in all; data move starts at write $first; the last write (n=$W) is the boot sector (volume size field)"
  local calfiles
  calfiles="$(verify_files "$cal")"
  rc=0
  local again
  again="$(printf 'y\n' | ntfsresize --size "$target" "$cal" 2>&1 | tr '\r' '\n' | grep -E '^(ERROR|Nothing|Successfully)' | head -1)" || true
  printf 'y\n' | ntfsresize --size "$target" "$cal" >/dev/null 2>&1 || rc=$?
  observe "$cal" "$target"
  emit "  [$label] completed shrink (image truncated to volume+1 sector): files=$calfiles, ntfsfix_n=$O_FIXN, ntfsresize_dry_run=$O_RESIZE; plain rerun of the same shrink exits $rc [${again:-no message}]"
  [ "$calfiles" = intact ] || RETRY_LOSS=1
  rm -f "$cal"

  local -a points=("A before the first write:1" "F flag set, no data moved:3" "B mid data move:$B" "C all metadata, before size field:$W")
  if [ "$bisect" = 1 ]; then
    local lo=3 hi="$B"
    openable "$lo" "$target" || die "state at write $lo should still open"
    if openable "$hi" "$target"; then
      emit "  [$label] no break found before the middle of the move"
    else
      while [ $((hi - lo)) -gt 1 ]; do
        local mid=$(((lo + hi) / 2))
        if openable "$mid" "$target"; then lo="$mid"; else hi="$mid"; fi
      done
      brk="$hi"
      emit "  [$label] first write that makes the volume unopenable: n=$brk (the update of the \$MFTMirr record to its new place); writes $brk..$((W - 1)) of $W are the danger zone"
      points+=("D one write before it:$((brk - 1))" "E just after it:$brk")
    fi
  fi

  emit "  [$label] kill_point: state after the kill | after a plain re-run of ntfsresize --size, then the forced one"
  local p name n
  for p in "${points[@]}"; do
    name="${p%:*}"; n="${p##*:}"
    cp --sparse=always "$WORK/base.img" "$WORK/k.img"
    kill_resize "$WORK/k.img" "$n" "$target"
    observe "$WORK/k.img" "$target"
    emit "$(row_of "$name (n=$n)")"
    retry "$WORK/k.img" "$target"
    if [ "$R_DONE" = yes ]; then
      observe "$WORK/k.img" "$target"
      emit "      retry: plain_rc=$R_PLAIN forced_rc=$R_FORCE completed=yes -> info_f=$O_INFO ntfsfix_n=$O_FIXN files=$O_FILES"
      if [ "$O_FILES" != intact ]; then RETRY_LOSS=1; RETRY_UNSAFE+=" [${label%% *}:${name%% *}]"
      elif [ "$O_INFO" != 0 ]; then RETRY_UNSAFE+=" [${label%% *}:${name%% *}]"
      else RETRY_OK+=" [${label%% *}:${name%% *}:$([ "$R_PLAIN" = 0 ] && echo plain || echo needs-f)]"; fi
    else
      emit "      retry: plain_rc=$R_PLAIN forced_rc=$R_FORCE completed=no (no ntfs-3g tool can resume this volume)"
      RETRY_UNSAFE+=" [${label%% *}:${name%% *}]"
    fi
    rm -f "$WORK/k.img"
  done
}

# ---- hibernated / clean / marked probe on small images --------------------------
probe_codes() {
  local s="$WORK/small" rc rw ro
  mkdir -p "$s"
  truncate -s 64M "$s/clean.img"
  mkntfs -F -Q -q "$s/clean.img" >/dev/null 2>&1
  python3 -I -c 'import random,sys; sys.stdout.buffer.write(random.Random("small").randbytes(1000000))' >"$s/data.bin"
  ntfscp -f "$s/clean.img" "$s/data.bin" data.bin >/dev/null 2>&1
  cp --sparse=always "$s/clean.img" "$s/hib.img"
  { printf 'hibr'; head -c 100000 /dev/zero; } >"$s/hib.bin"
  ntfscp -f "$s/hib.img" "$s/hib.bin" hiberfil.sys >/dev/null 2>&1
  cp --sparse=always "$s/clean.img" "$s/marked.img"
  kill_resize "$s/marked.img" 3 32M
  local v
  emit "HIBERNATED_PROBE:"
  for v in clean hib marked; do
    cp --sparse=always "$s/$v.img" "$s/x.img"
    rw=0; ntfs-3g.probe --readwrite "$s/x.img" >/dev/null 2>&1 || rw=$?
    cp --sparse=always "$s/$v.img" "$s/x.img"
    ro=0; ntfs-3g.probe --readonly "$s/x.img" >/dev/null 2>&1 || ro=$?
    rc=0; printf 'y\n' | ntfsresize --no-action --size 32M "$s/$v.img" >/dev/null 2>&1 || rc=$?
    local label="$v"
    [ "$v" = hib ] && label=hibernated
    [ "$v" = marked ] && label="marked_for_check"
    emit "  $label: ntfs-3g.probe --readwrite exit=$rw (--readonly exit=$ro); ntfsresize --no-action --size 32M (no -f) exit=$rc"
  done
  emit "  not_ntfs (for scale): ntfs-3g.probe --readwrite exit=$(echo junk >"$s/junk.img"; rc=0; ntfs-3g.probe --readwrite "$s/junk.img" >/dev/null 2>&1 || rc=$?; echo $rc)"
}

# ---- main --------------------------------------------------------------------
build_shim
make_base
echo "base volume ready: $(du -sh --apparent-size "$WORK/base.img" | cut -f1) image, known files: ${#KNOWN[@]}" >&2

emit "RESIZE_INTERRUPT_STATES:"
emit "  Each kill is ntfsresize --size SIGKILLed just before its Nth write to the image."
emit "  Columns: ntfsresize --info -f exit; ntfsfix -n exit and whether it says the volume is marked for a Windows check;"
emit "  ntfsresize --no-action --size TARGET without -f (ok | refuses_marked | cannot_open); ntfs-3g.probe --readwrite exit (on a copy);"
emit "  files = sha256 of every known file via ntfscat -f."
run_scenario "S1 2GiB->1G (mirror must move)" 1G 1
run_scenario "S2 2GiB->1500M (mirror stays below the new end)" 1500M 0

probe_codes

if [ -n "$RETRY_UNSAFE" ]; then
  emit "RESIZE_RETRY_SAFE=no"
  emit "  a clean completed re-run was not possible in:$RETRY_UNSAFE"
else
  emit "RESIZE_RETRY_SAFE=yes"
fi
if [ "$RETRY_LOSS" = 1 ]; then emit "  A COMPLETED retry left a file with a different sha256: stop and report (Install beside is Replace-only until the founder decides)"; fi

emit "MARKED_FOR_CHECK_RULE:"
emit "  detect: ntfs-3g.probe --readwrite does not see the mark; ntfsresize --no-action --size N without -f does ('scheduled for check', exit 1)"
emit "  not ours (no ResizeFs started in our journal): refuse in plain words and tell the user to start Windows once and shut it down fully, then try again"
emit "  ours (journal says ResizeFs started): look at ntfsresize --info -f; exit 0 -> continue with ntfsresize -f --size N; exit non-zero -> stop, the volume cannot be opened by any ntfs-3g tool"
emit "  retries that completed with every file intact:$RETRY_OK"
emit "  retries that could not complete or left the volume unusable:$RETRY_UNSAFE"

printf '%s' "$RESULTS"
require_table || exit 1
[ "$RETRY_LOSS" = 0 ] || exit 1
exit 0
