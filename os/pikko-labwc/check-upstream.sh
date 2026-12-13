#!/usr/bin/env bash
# Says whether Ubuntu's labwc has moved past the version pikko-labwc is cut from.
#   os/pikko-labwc/check-upstream.sh
# Prints `up to date` (exit 0), or
#   Ubuntu has labwc <v>, pikko-labwc is cut from <UPSTREAM>
# or
#   Ubuntu has wlroots <v>, pikko-labwc builds wlroots <WLROOTS> (see wlroots-patches/)
# (exit 1). Exit 2 when the answer cannot be read. It asks `apt-cache policy
# labwc` inside the build image (PIKKO_LABWC_IMAGE, default pikko-labwc-build,
# built from build.Dockerfile when missing). PIKKO_LABWC_APT_POLICY names a
# file holding an `apt-cache policy` answer, used instead (the test's fake).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
IMAGE="${PIKKO_LABWC_IMAGE:-pikko-labwc-build}"
UPSTREAM="$(tr -d '[:space:]' <"$HERE/UPSTREAM")"

if [ -n "${PIKKO_LABWC_APT_POLICY:-}" ]; then
  policy="$(cat "$PIKKO_LABWC_APT_POLICY")"
else
  if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -t "$IMAGE" - <"$HERE/build.Dockerfile" >&2
  fi
  policy="$(docker run --rm "$IMAGE" bash -c 'apt-get update -qq >/dev/null && apt-cache policy labwc')"
fi

candidate="$(sed -n 's/^[[:space:]]*Candidate:[[:space:]]*//p' <<<"$policy" | head -n 1)"
if [ -z "$candidate" ] || [ "$candidate" = "(none)" ]; then
  echo "check-upstream: no labwc candidate in apt's answer" >&2
  exit 2
fi

if [ "$candidate" != "$UPSTREAM" ]; then
  echo "Ubuntu has labwc $candidate, pikko-labwc is cut from $UPSTREAM"
  exit 1
fi

# The wlroots built into pikko-labwc (WLROOTS, with wlroots-patches/). Ubuntu
# moving on may mean the patches are no longer needed, or no longer apply.
# PIKKO_WLROOTS_APT_POLICY names a file holding an `apt-cache policy libwlroots-0.19`
# answer; with only PIKKO_LABWC_APT_POLICY set (the test's fake) this is skipped.
if [ -n "${PIKKO_WLROOTS_APT_POLICY:-}" ]; then
  wpolicy="$(cat "$PIKKO_WLROOTS_APT_POLICY")"
elif [ -z "${PIKKO_LABWC_APT_POLICY:-}" ]; then
  wpolicy="$(docker run --rm "$IMAGE" bash -c 'apt-get update -qq >/dev/null && apt-cache policy libwlroots-0.19')"
else
  wpolicy=""
fi
if [ -n "$wpolicy" ]; then
  WLROOTS="$(tr -d '[:space:]' <"$HERE/WLROOTS")"
  wcandidate="$(sed -n 's/^[[:space:]]*Candidate:[[:space:]]*//p' <<<"$wpolicy" | head -n 1)"
  if [ -z "$wcandidate" ] || [ "$wcandidate" = "(none)" ]; then
    echo "check-upstream: no wlroots candidate in apt's answer" >&2
    exit 2
  fi
  if [ "$wcandidate" != "$WLROOTS" ]; then
    echo "Ubuntu has wlroots $wcandidate, pikko-labwc builds wlroots $WLROOTS (see wlroots-patches/)"
    exit 1
  fi
fi
echo "up to date"
