#!/usr/bin/env bash
# The build caches of CI jobs on the pikko-box runners (ci.yml's self-hosted
# jobs; on GitHub's runners those jobs use actions/cache instead).
#
#   tools/box-ci-cache.sh env            lines for $GITHUB_ENV (below)
#   tools/box-ci-cache.sh room [GB]      make room when less than GB (60) is free
#   tools/box-ci-cache.sh stamp          mark this runner's cache volumes as used now
#   tools/box-ci-cache.sh report         what the caches take on this computer
#
# env: the run scripts (desktop/docker/rig-run.sh, ui-run.sh, os/pikko-labwc/
# build-run.sh) keep Rust target folders, the cargo registry, node_modules and
# npm's cache in named Docker volumes, and build their images only when the
# image's Dockerfile changed. On a runner they get:
#   - volumes of their own runner (pikko-ci-<runner>-...): several runners share
#     one computer, and two builds must never write one target folder at once.
#     A runner runs one job at a time, so its volumes have one writer.
#   - images tagged with their Dockerfile's hash (pikko-rig:<hash>), built once
#     per computer and kept while the Dockerfile is unchanged; a branch with
#     another Dockerfile gets its own tag instead of replacing the one a
#     running job uses.
#   - the rig's AppArmor profile (tools/box/pikko-rig.apparmor) when the
#     computer has it loaded, and 9 GB a container (three runners share 32 GB).
#
# room: when space is low, the build cache older than a day goes first, then
# the cache volumes (pikko-*) least recently used first, one by one, until
# there is room again. A volume in use is never removed (Docker refuses), and
# images are never removed. stamp (at the end of every job, success or not)
# records when this runner's volumes were last used; a volume never stamped
# counts from when it was made.
set -euo pipefail

IMG=ubuntu:26.04
STAMP=.pikko-last-use

runner_prefix() {
  local name="${RUNNER_NAME:?RUNNER_NAME is not set (run this from a CI job)}"
  # Docker volume names allow [a-zA-Z0-9_.-].
  printf 'pikko-ci-%s' "$(printf '%s' "$name" | tr -c 'a-zA-Z0-9_.-' '-')"
}

hash12() { sha256sum "$1" | cut -c1-12; }

cmd_env() {
  local root p
  root="$(cd "$(dirname "$0")/.." && pwd)"
  p="$(runner_prefix)"
  echo "RIG_IMAGE=pikko-rig:$(hash12 "$root/desktop/docker/rig.Dockerfile")"
  echo "UI_IMAGE=pikko-ui:$(hash12 "$root/desktop/docker/ui.Dockerfile")"
  echo "PIKKO_LABWC_IMAGE=pikko-labwc-build:$(hash12 "$root/os/pikko-labwc/build.Dockerfile")"
  echo "RIG_VOLUME_PREFIX=$p-rig"
  echo "UI_VOLUME_PREFIX=$p-ui"
  echo "PIKKO_DOCKER_MEMORY=9g"
  if docker run --rm --network none --security-opt apparmor=pikko-rig "$IMG" true >/dev/null 2>&1; then
    echo "PIKKO_RIG_APPARMOR=pikko-rig"
  else
    echo "box-ci-cache: the pikko-rig AppArmor profile is not loaded here (tools/box-apparmor.sh); the rig runs under Docker's default profile" >&2
  fi
}

free_gb() {
  local dir
  dir="$(docker info -f '{{.DockerRootDir}}' 2>/dev/null || echo /)"
  df --output=avail -k "$dir" 2>/dev/null | tail -1 | awk '{ print int($1 / 1024 / 1024) }' ||
    df --output=avail -k / | tail -1 | awk '{ print int($1 / 1024 / 1024) }'
}

# "<epoch> <volume>" for every pikko-* volume, least recently used first.
volumes_by_last_use() {
  local vols=() args=() v t
  mapfile -t vols < <(docker volume ls -q --filter name='^pikko-')
  [ "${#vols[@]}" -gt 0 ] || return 0
  for v in "${vols[@]}"; do args+=(-v "$v:/c/$v:ro"); done
  declare -A seen=()
  while read -r t v; do seen[$v]=$t; done < <(
    docker run --rm --network none "${args[@]}" "$IMG" \
      sh -c "for d in /c/*; do [ -f \"\$d/$STAMP\" ] && echo \"\$(cat \"\$d/$STAMP\") \${d#/c/}\"; done; true")
  for v in "${vols[@]}"; do
    t="${seen[$v]:-}"
    if [ -z "$t" ]; then
      t="$(date -d "$(docker volume inspect -f '{{.CreatedAt}}' "$v")" +%s 2>/dev/null || echo 0)"
    fi
    echo "$t $v"
  done | sort -n
}

cmd_room() {
  local want="${1:-60}" free t v
  free="$(free_gb)"
  echo "free: $free GB (wanted: $want GB)"
  [ "$free" -lt "$want" ] || return 0
  docker builder prune -f --filter until=24h >/dev/null 2>&1 || true
  free="$(free_gb)"
  echo "free after the old build cache went: $free GB"
  while [ "$free" -lt "$want" ] && read -r t v; do
    if docker volume rm "$v" >/dev/null 2>&1; then
      echo "removed $v (last used $(date -u -d "@$t" '+%F %H:%M') UTC)"
      free="$(free_gb)"
    fi
  done < <(volumes_by_last_use)
  echo "free now: $free GB"
}

cmd_stamp() {
  local p args=() v
  p="$(runner_prefix)"
  while read -r v; do args+=(-v "$v:/c/$v"); done < <(docker volume ls -q --filter name="^$p-")
  [ "${#args[@]}" -gt 0 ] || return 0
  docker run --rm --network none "${args[@]}" "$IMG" \
    sh -c "now=\$(date +%s); for d in /c/*; do echo \"\$now\" > \"\$d/$STAMP\"; done"
}

cmd_report() {
  echo "free: $(free_gb) GB"
  docker system df || true
  echo "--- volumes and their size"
  docker system df -v 2>/dev/null | sed -n '/^Local Volumes/,/^Build [Cc]ache/p' | grep -E '^VOLUME NAME|^pikko-' || true
  echo "--- CI cache volumes (last used, oldest first)"
  volumes_by_last_use | while read -r t v; do echo "$(date -u -d "@$t" '+%F %H:%M') $v"; done
}

case "${1:-}" in
  env) cmd_env ;;
  room) shift; cmd_room "$@" ;;
  stamp) cmd_stamp ;;
  report) cmd_report ;;
  *) echo "usage: tools/box-ci-cache.sh env | room [GB] | stamp | report" >&2; exit 2 ;;
esac
