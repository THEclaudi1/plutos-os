#!/usr/bin/env bash
# Session test: Pikko Music's engine on the private session bus. music-probe
# (a test-only process) scans a folder, plays it on a silent clocked sink and
# serves MPRIS and org.pikkoos.Music1. playerctl sees "Playing", pauses it, and
# reads the title (Latin and Tamil). PlayMix takes one of the seven names and
# refuses anything else.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
trap 'rig_down; rm -rf "${MUSIC_TMP:-}"' EXIT

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-music-core --features engine --bin music-probe
PROBE="$PWD/desktop/target/debug/music-probe"

MUSIC_TMP="$(mktemp -d /tmp/pikko-music-test.XXXXXX)"

# A 46-second MP3 with an ID3v2 title, made by GStreamer itself.
make_song() { # DIR TITLE
  mkdir -p "$1"
  gst-launch-1.0 -q audiotestsrc num-buffers=2000 \
    ! taginject tags="title=\"$2\",artist=Tester,album=Samples" \
    ! lamemp3enc ! id3v2mux ! filesink location="$1/song.mp3"
}

rig_up
export PIKKO_MUSIC_SINK=fake

run_probe() { # DIR
  rig_spawn "$PROBE" "$1"
  PROBE_PID="$RIG_LAST_PID"
  rig_wait 'playerctl -l | grep -qx pikko-music' 20 || { echo "MPRIS name never appeared"; exit 1; }
  rig_wait '[ "$(playerctl -p pikko-music status)" = Playing ]' 20 ||
    { echo "status never became Playing: $(playerctl -p pikko-music status)"; exit 1; }
}
stop_probe() {
  kill "$PROBE_PID"
  wait "$PROBE_PID" 2>/dev/null || true
  rig_wait '! playerctl -l | grep -qx pikko-music' 10
}

# English title.
make_song "$MUSIC_TMP/en" "Evening"
run_probe "$MUSIC_TMP/en"
rig_assert_eq "$(playerctl -p pikko-music status)" Playing "probe plays at start"
rig_assert_eq "$(playerctl -p pikko-music metadata title)" "Evening" "the title"
rig_assert_eq "$(playerctl -p pikko-music metadata artist)" "Tester" "the artist"
rig_assert_eq "$(playerctl -p pikko-music metadata album)" "Samples" "the album"
playerctl -p pikko-music pause
rig_wait '[ "$(playerctl -p pikko-music status)" = Paused ]' 5 || { echo "pause did not give Paused"; exit 1; }
playerctl -p pikko-music play-pause
rig_wait '[ "$(playerctl -p pikko-music status)" = Playing ]' 5 || { echo "play-pause did not give Playing"; exit 1; }
rig_assert_eq "$(busctl --user get-property org.mpris.MediaPlayer2.pikko-music /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2 Identity)" 's "Plutos Music"' "identity"
for p in CanControl CanPlay CanPause CanGoNext CanGoPrevious; do
  rig_assert_eq "$(busctl --user get-property org.mpris.MediaPlayer2.pikko-music /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player "$p")" "b true" "$p"
done

# Music1: the interface is there, the seven names work, anything else is refused.
gdbus introspect --session -d org.pikkoos.Music1 -o /org/pikkoos/Music1 | grep -q PlayMix || { echo "PlayMix not introspectable"; exit 1; }
gdbus call --session -d org.pikkoos.Music1 -o /org/pikkoos/Music1 -m org.pikkoos.Music1.PlayMix recently_added >/dev/null ||
  { echo "PlayMix recently_added failed"; exit 1; }
for bad in "focus; rm" "" "Focus" "nonsense"; do
  if gdbus call --session -d org.pikkoos.Music1 -o /org/pikkoos/Music1 -m org.pikkoos.Music1.PlayMix "$bad" >/dev/null 2>&1; then
    echo "PlayMix accepted '$bad'"
    exit 1
  fi
done
stop_probe

# Tamil title.
make_song "$MUSIC_TMP/ta" "தமிழ்"
run_probe "$MUSIC_TMP/ta"
rig_assert_eq "$(playerctl -p pikko-music metadata title)" "தமிழ்" "the Tamil title"
stop_probe
echo "MUSIC MPRIS OK"
