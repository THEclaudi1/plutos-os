#!/usr/bin/env bash
# Runs a command in the OS rig (two roles, see os.Dockerfile).
#   os/docker/os-run.sh [--privileged] [--role build|run] <cmd...>
#   os/docker/os-run.sh [--privileged] --both SCRIPT [args]   # SCRIPT build, then SCRIPT run
# build role: linux/amd64 (emulated on an Apple-silicon host). run role: native, for QEMU.
# On an amd64 host both roles use one image. Images are labelled with the Dockerfile
# hash and rebuilt only when it changes. The repository is mounted at /src, os/target
# lives in a named volume per role, and $OS_WORK (os/target/work) is mounted at /work
# in both roles. OS_RIG_SUFFIX (for example -sp6) is appended to image and volume names.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
DOCKERFILE="$HERE/os.Dockerfile"
SUFFIX="${OS_RIG_SUFFIX:-}"
OS_WORK="${OS_WORK:-$REPO/os/target/work}"

usage() {
  echo "usage: os/docker/os-run.sh [--privileged] [--role build|run] <cmd...>" >&2
  echo "       os/docker/os-run.sh [--privileged] --both SCRIPT [args]" >&2
  exit 2
}

PRIV=0
ROLE=build
BOTH=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --privileged) PRIV=1; shift ;;
    --role) [ "$#" -ge 2 ] || usage; ROLE="$2"; shift 2 ;;
    --both) BOTH=1; shift ;;
    --) shift; break ;;
    -*) usage ;;
    *) break ;;
  esac
done
[ "$#" -gt 0 ] || usage
case "$ROLE" in build | run) ;; *) usage ;; esac

hash_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

WANT="$(hash_of "$DOCKERFILE")"
# PIKKO_DOCKER_MEMORY (e.g. 16g): the most memory the container may use, swap
# included (the test box keeps the rest of its memory for its owner).
MEM=()
[ -n "${PIKKO_DOCKER_MEMORY:-}" ] && MEM=(--memory "$PIKKO_DOCKER_MEMORY" --memory-swap "$PIKKO_DOCKER_MEMORY")
case "$(uname -m)" in x86_64 | amd64) AMD64_HOST=1 ;; *) AMD64_HOST=0 ;; esac

ensure_image() { # role
  local role="$1" image="pikko-os-rig-$1$SUFFIX" target platform=()
  local have
  have="$(docker image inspect --format '{{ index .Config.Labels "org.pikkoos.rig.dockerfile" }}' "$image" 2>/dev/null || true)"
  if [ "$have" != "$WANT" ]; then
    if [ "$AMD64_HOST" = 1 ]; then
      target=both
    else
      target="$role"
    fi
    [ "$role" = build ] && [ "$AMD64_HOST" = 0 ] && platform=(--platform linux/amd64)
    echo "os-run: building $image (target $target)" >&2
    # Empty build context: the Dockerfile copies nothing in from the host.
    docker build ${platform[@]+"${platform[@]}"} --target "$target" \
      --label "org.pikkoos.rig.dockerfile=$WANT" -t "$image" - <"$DOCKERFILE" >&2
  fi
}

run_in() { # role cmd...
  local role="$1"
  shift
  ensure_image "$role"
  local image="pikko-os-rig-$role$SUFFIX" opts=() tty=()
  [ "$AMD64_HOST" = 0 ] && [ "$role" = build ] && opts+=(--platform linux/amd64)
  [ "$PRIV" = 1 ] && opts+=(--privileged)
  if [ -t 0 ] && [ -t 1 ]; then tty=(-it); fi
  mkdir -p "$OS_WORK"
  docker run --rm ${MEM[@]+"${MEM[@]}"} ${tty[@]+"${tty[@]}"} ${opts[@]+"${opts[@]}"} \
    -e "QEMU_ALLOW_KVM=${QEMU_ALLOW_KVM:-0}" -e "OS_ROLE=$role" \
    -v "$REPO:/src" \
    -v "pikko-os-target-$role$SUFFIX:/src/os/target" \
    -v "$OS_WORK:/work" \
    -w /src \
    "$image" "$@"
}

if [ "$BOTH" = 1 ]; then
  script="$1"
  shift
  run_in build bash "$script" build "$@"
  run_in run bash "$script" run "$@"
else
  run_in "$ROLE" "$@"
fi
