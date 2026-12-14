#!/usr/bin/env bash
# The release debs (os/docker/release-build.sh) as a resumable run: named volumes hold the
# cargo target directories and caches, so a rerun continues where a failed one stopped
# (a plain "docker build" loses a whole layer on any failure).
#   os/docker/release-resumable.sh VERSION OUTDIR [--platform linux/amd64]
# --platform (default: the host's) builds another architecture under emulation; on an
# arm64 host with linux/amd64 the image gets a tar shim (os/docker/emulation/tar-shim),
# because GNU tar fails under Rosetta. Volumes are named pikko-release-all-<arch>-*.
# PIKKO_APT_KEYRING_FILE (repo-relative path of the public apt keyring) makes pikko-os-image
# ship an enabled apt source, as in a CI release.
# Wrap it in the slot: tools/local-slot.sh "<what>" -- os/docker/release-resumable.sh ...
set -euo pipefail
[ "$#" -ge 2 ] || { echo "usage: release-resumable.sh VERSION OUTDIR [--platform linux/amd64]" >&2; exit 2; }
VERSION="$1"; OUT="$2"; shift 2
PLATFORM=""
[ "${1:-}" = "--platform" ] && PLATFORM="${2:?}"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
case "$(uname -m)" in x86_64 | amd64) HOST=amd64 ;; *) HOST=arm64 ;; esac
ARCH="${PLATFORM#linux/}"; ARCH="${ARCH:-$HOST}"
IMAGE="pikko-release-builder-all-$ARCH"
P="pikko-release-all-$ARCH"
plat=(); [ -n "$PLATFORM" ] && plat=(--platform "$PLATFORM")
mkdir -p "$OUT"
{
  awk '/^ARG PIKKO_VERSION/{exit} {print}' "$HERE/release-package.Dockerfile"
  if [ "$ARCH" != "$HOST" ]; then
    echo 'RUN apt-get update && apt-get install -y --no-install-recommends libarchive-tools && rm -rf /var/lib/apt/lists/*'
    echo 'COPY os/docker/emulation/tar-shim /usr/local/bin/tar'
  fi
} | docker build ${plat[@]+"${plat[@]}"} -f - -t "$IMAGE" "$REPO"
docker run --rm ${plat[@]+"${plat[@]}"} \
  -v "$P-core-target:/src/core/target" -v "$P-desktop-target:/src/desktop/target" \
  -v "$P-os-target:/src/os/target" -v "$P-livenote-target:/src/os/live/pikko-live-note/target" \
  -v "$P-cargo-registry:/root/.cargo/registry" -v "$P-cargo-git:/root/.cargo/git" \
  -v "$P-npm-cache:/root/.npm" -v "$OUT:/out" \
  ${PIKKO_APT_KEYRING_FILE:+-e "PIKKO_APT_KEYRING=/src/$PIKKO_APT_KEYRING_FILE"} \
  "$IMAGE" bash os/docker/release-build.sh "$VERSION" /out
