#!/usr/bin/env bash
# The computer-control bar (Task 21), against the real shell with its test
# hooks, called as the allowed helper pair (cc_lib.sh), on the trusted layout.
#   bar_view_absent_at_rest             State().surfaces has no `ccbar` before a
#     session, one after Bar working, none after Bar hidden (or looking)
#   one_bar_per_output                  two outputs: one bar on each, a second
#     Bar call opens no more, a plugged-in output gets one, an unplugged
#     output takes its bar with it
#   pause_button_queues_a_pause_event_once   the bar's page asks twice (a
#     double-click): TakeEvents has one `pause`, and none after
#   bar_rect_is_reported_protected      one `bar` entry per output in
#     State().protected, 720x40, centred along the top of its own output, and
#     gone after Bar hidden
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=cc_lib.sh
. desktop/docker/cc-tests/cc_lib.sh
trap rig_down EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
shell_build

rig_up --trusted
shell_start
cc_pair_setup

# bars: the connectors of the visible bars, sorted, comma-joined.
bars() { shell_json "','.join(sorted(x['output'] for x in s['surfaces'] if x['kind'] == 'ccbar' and x['visible']))"; }
# every_bar: how many bar surfaces exist at all (visible or not).
every_bar() { shell_json "len([x for x in s['surfaces'] if x['kind'] == 'ccbar'])"; }
bar_rects() { shell_json "len([p for p in s['protected'] if p['what'] == 'bar'])"; }
events_of() { cc_call TakeEvents | grep -o "'[a-z_]*'" | tr -d "'" | paste -sd, -; }

# ---- bar_view_absent_at_rest
rig_assert_eq "$(every_bar)" 0 "no bar before a session"
cc_call Bar looking "" >/dev/null
sleep 1
rig_assert_eq "$(every_bar)" 0 "looking shows only the dot, never a bar"
cc_call Bar working "Opening Files" >/dev/null
rig_wait '[ "$(bars)" = "HEADLESS-1" ]' 20 || rig_assert_eq "$(bars)" "HEADLESS-1" "a working session shows its bar"
cc_call Bar hidden "" >/dev/null
rig_wait '[ "$(every_bar)" = 0 ]' 10 || rig_assert_eq "$(every_bar)" 0 "hidden frees the bar's view"
rig_assert_eq "$(bar_rects)" 0 "no bar rectangle after hidden"
echo "ok: bar_view_absent_at_rest"

# ---- one_bar_per_output
rig_output_add HEADLESS-2
cc_call Bar working "Typing" >/dev/null
rig_wait '[ "$(bars)" = "HEADLESS-1,HEADLESS-2" ]' 20 || rig_assert_eq "$(bars)" "HEADLESS-1,HEADLESS-2" "one bar on each output"
cc_call Bar working "Typing more" >/dev/null
cc_call Bar paused "Paused" >/dev/null
sleep 1
rig_assert_eq "$(every_bar)" 2 "later Bar calls open no more bars"
rig_output_add HEADLESS-3
rig_wait '[ "$(bars)" = "HEADLESS-1,HEADLESS-2,HEADLESS-3" ]' 20 || rig_assert_eq "$(bars)" "three bars" "a plugged-in output gets a bar"
rig_output_remove HEADLESS-3
rig_wait '[ "$(bars)" = "HEADLESS-1,HEADLESS-2" ]' 20 || rig_assert_eq "$(bars)" "HEADLESS-1,HEADLESS-2" "an unplugged output takes its bar with it"
cc_call Bar working "Typing" >/dev/null
echo "ok: one_bar_per_output"

# ---- bar_rect_is_reported_protected
rig_wait '[ "$(bar_rects)" = 2 ]' 10 || rig_assert_eq "$(bar_rects)" 2 "one bar entry per output in protected"
read -r X1 Y1 W1 H1 < <(shell_json "' '.join(str(round(v)) for v in sorted([p for p in s['protected'] if p['what'] == 'bar'], key=lambda p: p['rect'][0])[0]['rect'])")
read -r X2 Y2 W2 H2 < <(shell_json "' '.join(str(round(v)) for v in sorted([p for p in s['protected'] if p['what'] == 'bar'], key=lambda p: p['rect'][0])[1]['rect'])")
echo "bar rects: $X1,$Y1 ${W1}x$H1  $X2,$Y2 ${W2}x$H2"
[ "$W1" = 720 ] && [ "$H1" = 40 ] && [ "$W2" = 720 ] && [ "$H2" = 40 ] || rig_assert_eq "${W1}x$H1 ${W2}x$H2" "720x40 720x40" "a bar's rect is its whole surface"
[ "$X1" -ge 0 ] && [ "$((X1 + W1))" -le 1440 ] || rig_assert_eq "$X1" "inside 0..1440" "the first bar is on the first output"
[ "$X2" -ge 1440 ] && [ "$((X2 + W2))" -le 2880 ] || rig_assert_eq "$X2" "inside 1440..2880" "the second bar is on the second output, in layout points"
[ "$((X1 + W1 / 2))" = 720 ] || rig_assert_eq "$((X1 + W1 / 2))" 720 "a bar is centred along its output"
[ "$Y1" -le 40 ] || rig_assert_eq "$Y1" "<= 40" "a bar sits along the top"
# The bar is not mistaken for anything else in the guard's answer.
rig_assert_eq "$(shell_json "len([p for p in s['protected'] if p['what'] == 'bar' and not p['surface'].startswith('ccbar')])")" 0 "bar entries belong to the bar"
cc_call Bar hidden "" >/dev/null
rig_wait '[ "$(bar_rects)" = 0 ]' 10 || rig_assert_eq "$(bar_rects)" 0 "the bar rectangles go with the bars"
echo "ok: bar_rect_is_reported_protected"

# ---- pause_button_queues_a_pause_event_once
cc_call Bar working "Opening Files" >/dev/null
rig_wait '[ "$(bars)" = "HEADLESS-1,HEADLESS-2" ]' 20 || rig_assert_eq "$(bars)" "two bars" "the bars are back"
rig_assert_eq "$(events_of)" "" "nothing pressed yet"
press_as_bar() { shell_call_as ccbar "{\"id\":$1,\"body\":{\"call\":\"$2\"}}" >/dev/null; }
press_as_bar 1 cc_pause
press_as_bar 2 cc_pause
rig_assert_eq "$(events_of)" "pause" "a double-click is one pause"
rig_assert_eq "$(events_of)" "" "and the event is taken once"
press_as_bar 3 cc_stop
rig_assert_eq "$(events_of)" "stop" "Stop queues a stop"
# A page that isn't the bar can't press its buttons.
out="$(shell_call_as dock '{"id":4,"body":{"call":"cc_stop"}}' 2>&1 || true)"
case "$out" in
  *'"err":"'*) ;;
  *) rig_assert_eq "$out" "a refusal" "the dock may not press the bar's buttons" ;;
esac
rig_assert_eq "$(events_of)" "" "a refused press queues nothing"
# No bar, no press.
cc_call Bar hidden "" >/dev/null
rig_wait '[ "$(every_bar)" = 0 ]' 10
press_as_bar 5 cc_pause || true
rig_assert_eq "$(events_of)" "" "a press with no bar on screen queues nothing"
echo "ok: pause_button_queues_a_pause_event_once"
echo "ccbar OK"
