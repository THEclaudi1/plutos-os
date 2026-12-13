# Shared by t_window_anim.sh and t_window_anim_off.sh: the test hook's `anim`
# counters of pikko-labwc's window animations. Source after rig.sh, with
# PIKKO_LABWC_TEST_SOCK set. The `anim` line is
# {"started","finished","frames","active","declined","enabled"}.
# shellcheck shell=bash

# anim_hook: one `anim` line from the test socket.
anim_hook() {
  python3 - "$PIKKO_LABWC_TEST_SOCK" <<'PY'
import socket
import sys

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.settimeout(5)
s.sendall(b"anim\n")
buf = b""
while not buf.endswith(b"\n"):
    chunk = s.recv(4096)
    if not chunk:
        break
    buf += chunk
sys.stdout.write(buf.decode())
PY
}

# anim_get FIELD: one counter.
anim_get() { anim_hook | jq -r ".$1"; }

# anim_settled: no animation is running.
anim_settled() { [ "$(anim_get active)" = 0 ]; }

# labwc_rss_kb / labwc_fds: the compositor's resident memory and open files.
labwc_rss_kb() { awk '/^VmRSS:/ {print $2}' "/proc/$RIG_LABWC_PID/status"; }
labwc_fds() { find "/proc/$RIG_LABWC_PID/fd" -mindepth 1 -maxdepth 1 2>/dev/null | wc -l; }
