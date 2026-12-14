#!/usr/bin/env bash
# Shared by t_table.sh and t_removal.sh. Runs on a Docker host (the remote runner), never
# inside the rig container: it builds the test binaries in the rig's build role, builds the
# pikko-ubuntu-desktop image and runs a script inside it, privileged, as a throwaway container.
#   source desktop-image.sh; desktop_run SCRIPT [env KEY=VAL ...]
# The container sees the repository read-only at /src and the built binaries at /bin-under-test.

DI_HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DI_REPO="$(cd "$DI_HERE/../../.." && pwd)"
DI_IMAGE="pikko-ubuntu-desktop${OS_RIG_SUFFIX:-}"

desktop_build() {
  local work="${OS_WORK:-$DI_REPO/os/target/work}"
  mkdir -p "$work/convert-bin"
  echo "[desktop-image] build the table harness in the rig" >&2
  # shellcheck disable=SC2016 # expands inside the rig container
  "$DI_REPO/os/docker/os-run.sh" bash -c '
    set -euo pipefail
    cargo build --quiet --manifest-path os/Cargo.toml -p pikko-os-core --example convert-table-harness
    cp "${CARGO_TARGET_DIR:-os/target}/debug/examples/convert-table-harness" /work/convert-bin/
  ' >&2
  echo "[desktop-image] build $DI_IMAGE (large: ubuntu-desktop-minimal)" >&2
  docker build --platform linux/amd64 -f "$DI_HERE/ubuntu-desktop.Dockerfile" \
    -t "$DI_IMAGE" "$DI_REPO/os/docker" >&2
}

desktop_run() { # SCRIPT [-e KEY=VAL ...]
  local script="$1"
  shift
  local work="${OS_WORK:-$DI_REPO/os/target/work}"
  docker run --rm --privileged --platform linux/amd64 "$@" \
    -v "$DI_REPO:/src:ro" -v "$work/convert-bin:/bin-under-test:ro" \
    "$DI_IMAGE" bash "/src/os/docker/convert-tests/$script"
}

desktop_build_convert() { # the real helper (test hooks) and CLI, built in the rig
  local work="${OS_WORK:-$DI_REPO/os/target/work}"
  mkdir -p "$work/convert-bin"
  echo "[desktop-image] build pikko-convert (helper with test hooks) in the rig" >&2
  # shellcheck disable=SC2016 # expands inside the rig container
  "$DI_REPO/os/docker/os-run.sh" bash -c '
    set -euo pipefail
    cargo build --quiet --manifest-path os/Cargo.toml -p pikko-convert --features test-hooks
    cp "${CARGO_TARGET_DIR:-os/target}/debug/pikko-convert" \
       "${CARGO_TARGET_DIR:-os/target}/debug/pikko-convert-helper" /work/convert-bin/
  ' >&2
}
