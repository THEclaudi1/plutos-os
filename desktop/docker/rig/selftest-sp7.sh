#!/usr/bin/env bash
# Rig self-test for the sub-project 7 additions: HEIC, GStreamer, MPRIS,
# desktop-file and PDF tooling are present in the image. Run it through the rig:
#   desktop/docker/rig-run.sh desktop/docker/rig/selftest-sp7.sh
set -euo pipefail

fail() { echo "RIG SP7 FAIL: $*" >&2; exit 1; }

desktop-file-validate --version >/dev/null 2>&1 || fail "desktop-file-validate missing"
pkg-config --exists libheif gstreamer-1.0 || fail "libheif or gstreamer-1.0 dev files missing"
gst-inspect-1.0 playbin3 vp8enc webmmux opusenc gtk4paintablesink pipewiresrc >/dev/null \
  || fail "a GStreamer element is missing (playbin3 vp8enc webmmux opusenc gtk4paintablesink pipewiresrc)"
playerctl --version >/dev/null || fail "playerctl missing"
v4l2-ctl --version >/dev/null || fail "v4l2-ctl missing"
pdfinfo -v >/dev/null 2>&1 || fail "pdfinfo missing"
python3 -c 'import dbusmock' || fail "python3-dbusmock missing"

# The brief's package list has no libheif-examples (heif-dec, heif-info), so
# the libde265 decoder plugin file is the check; heif-dec only adds to it.
compgen -G '/usr/lib/*/libheif/plugins/*libde265*' >/dev/null \
  || fail "libheif has no libde265 decoder plugin"
if command -v heif-dec >/dev/null 2>&1; then
  heif-dec --list-decoders 2>&1 | grep -qi libde265 || fail "heif-dec does not list libde265"
fi

echo "RIG SP7 OK"
