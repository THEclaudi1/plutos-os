#!/usr/bin/env bash
# pikko-labwc (unpatched labwc 0.9.3) stands in for labwc in the rig, and the
# rig additions work: ccwin.py, shared GSettings, the trusted-socket start.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-labwc-swap.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"

# The stock-labwc failure runs first. rig_up runs in this shell, not a
# subshell, so rig_down can stop what it started.
stock_fails_in_words() {
  local rc=0 labwc="$RIG_LABWC" trusted="${RIG_TRUSTED:-}"
  unset RIG_LABWC RIG_TRUSTED
  rig_up --trusted >"$TMP/stock.out" 2>&1 || rc=$?
  rig_down
  RIG_LABWC="$labwc"
  export RIG_LABWC
  if [ -n "$trusted" ]; then export RIG_TRUSTED="$trusted"; fi
  [ "$rc" -ne 0 ] || { echo "rig_up --trusted succeeded on stock labwc" >&2; return 1; }
  grep -qF "labwc did not create the trusted socket; is RIG_LABWC the pikko-labwc build?" "$TMP/stock.out" \
    || { cat "$TMP/stock.out" >&2; return 1; }
}
stock_fails_in_words
rig_assert_eq "stock-fails-in-words" "stock-fails-in-words" "rig_up_trusted_fails_in_words_on_stock_labwc"

rig_assert_eq "$("$RIG_LABWC" --version | head -1 | grep -c 0.9.3)" 1 "built from 0.9.3"

# The .deb: control fields.
DEB="$(ls /src/os/pikko-labwc/out/pikko-labwc_0.9.3-1pikko1_*.deb)"
rig_assert_eq "$(dpkg-deb -f "$DEB" Provides)" "labwc" "deb Provides: labwc"
rig_assert_eq "$(dpkg-deb -f "$DEB" Conflicts)" "labwc" "deb Conflicts: labwc"
rig_assert_eq "$(dpkg-deb -f "$DEB" Version)" "0.9.3-1pikko1" "deb version"

# Plain (non-trusted) start: the SP1 rig works on the swapped binary.
unset RIG_TRUSTED
rig_up
rig_assert_eq "$(rig_output_names | grep -c '^HEADLESS-1$')" 1 "wlr-randr lists HEADLESS-1"
rig_assert_eq "$(rig_real_display)" "$RIG_RUNTIME/wayland-0" "rig_real_display in the plain layout"

ccwin_paints_its_colour() {
  rig_spawn python3 desktop/docker/rig/ccwin.py --app-id cc.test --title Red \
    --colour FF0000 --log "$TMP/win.log" >"$TMP/win.out" 2>&1
  rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; return 1; }
  rig_wait 'rig_shot ccwin && [ "$(rig_pixel ccwin 720 450)" = "#FF0000" ]' 15 || true
  rig_shot ccwin
  rig_assert_eq "$(rig_pixel ccwin 720 450)" "#FF0000" "ccwin paints its colour"
  rig_type a
  rig_wait 'grep -qx key-press:a "$TMP/win.log"' 10 || true
  rig_assert_eq "$(grep -cx key-press:a "$TMP/win.log")" 1 "ccwin logs key-press:a"
}
ccwin_paints_its_colour

gsettings_are_shared_between_processes() {
  mkdir -p "$TMP/schemas"
  cat >"$TMP/schemas/org.pikkoos.cctest.gschema.xml" <<'XML'
<schemalist>
  <schema id="org.pikkoos.cctest" path="/org/pikkoos/cctest/">
    <key name="flag" type="b"><default>false</default><summary>t</summary></key>
  </schema>
</schemalist>
XML
  glib-compile-schemas "$TMP/schemas"
  GSETTINGS_SCHEMA_DIR="$TMP/schemas" bash -c 'gsettings set org.pikkoos.cctest flag true'
  rig_assert_eq "$(GSETTINGS_SCHEMA_DIR="$TMP/schemas" bash -c 'gsettings get org.pikkoos.cctest flag')" "true" \
    "gsettings are shared between processes"
}
gsettings_are_shared_between_processes
