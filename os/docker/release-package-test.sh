#!/usr/bin/env bash
# The release's package-set test (plan Task 15). Run as root in a clean
# ubuntu:26.04 by os/docker/release-package.Dockerfile (debs in /debs):
# - exactly the eleven packages are there, each with the right Architecture
#   (all for pikko-os, pikko-branding and pikko-os-image, the build architecture
#   for the rest);
# - they all carry one version (R6), pikko-labwc included;
# - no package owns a path under /home;
# - rollback: when the previous release's debs are mounted at /prev-debs, an
#   `apt-get -s install pkg=<prev> ...` for all of them can be satisfied;
# - the converted-machine set (the first ten) installs together and leaves
#   /etc/os-release byte-identical to Ubuntu's;
# - adding pikko-os-image turns it into ID=pikko.
# Prints RELEASE PACKAGE TEST OK.
set -euo pipefail
fail() { echo "FAIL: $*"; exit 1; }

ARCH="$(dpkg --print-architecture)"
ALL_ARCH="pikko-os pikko-branding pikko-os-image"
SET10="pikko pikko-desktop pikko-labwc pikko-greeter pikko-branding pikko-apps pikko-convert pikko-system pikko-live pikko-os"
ELEVEN="$SET10 pikko-os-image"

deb_of() { # package -> path (exactly one)
  local f
  f="$(ls /debs/"$1"_*.deb 2>/dev/null || true)"
  { [ -n "$f" ] && [ "$(printf '%s\n' "$f" | wc -l)" = 1 ]; } || { echo "FAIL: want exactly one $1 deb in /debs" >&2; exit 1; }
  printf '%s\n' "$f"
}

# 1. Exactly the eleven.
[ "$(ls /debs | wc -l)" = 11 ] || fail "/debs holds $(ls /debs | wc -l) files, not 11: $(ls /debs | tr '\n' ' ')"
for p in $ELEVEN; do deb_of "$p" >/dev/null; done

# 2. Architecture.
for p in $ELEVEN; do
  got="$(dpkg-deb -f "$(deb_of "$p")" Architecture)"
  want="$ARCH"
  case " $ALL_ARCH " in *" $p "*) want=all ;; esac
  [ "$got" = "$want" ] || fail "$p is Architecture: $got, wanted $want"
done

# 3. One version.
VERSION="$(dpkg-deb -f "$(deb_of pikko)" Version)"
[ -n "$VERSION" ] || fail "no version on pikko"
for p in $ELEVEN; do
  v="$(dpkg-deb -f "$(deb_of "$p")" Version)"
  [ "$v" = "$VERSION" ] || fail "$p is version $v, pikko is $VERSION"
done
if [ -n "${PIKKO_VERSION:-}" ]; then [ "$VERSION" = "$PIKKO_VERSION" ] || fail "version $VERSION is not the tag's $PIKKO_VERSION"; fi

# 4. Nothing in a home folder, checked on the debs themselves.
for p in $ELEVEN; do
  if dpkg-deb --fsys-tarfile "$(deb_of "$p")" | tar -t | sed 's|^\./|/|' | grep -E '^(/)?home(/|$)' >/dev/null; then
    fail "$p ships a path under /home"
  fi
done

# 5. Rollback to the previous release: satisfiable from its debs.
if ls /prev-debs/*.deb >/dev/null 2>&1; then
  mkdir -p /prev-repo
  cp /prev-debs/*.deb /prev-repo/
  (cd /prev-repo && apt-ftparchive packages . >Packages)
  echo 'deb [trusted=yes] file:/prev-repo ./' >/etc/apt/sources.list.d/pikko-prev.list
  apt-get update -qq >/dev/null
  PREV="$(dpkg-deb -f "$(ls /prev-repo/pikko_*.deb | head -n 1)" Version)"
  specs=()
  for f in /prev-repo/*.deb; do
    [ "$(dpkg-deb -f "$f" Version)" = "$PREV" ] && specs+=("$(dpkg-deb -f "$f" Package)=$PREV")
  done
  echo "rollback check: ${specs[*]}"
  apt-get -s install "${specs[@]}" >/tmp/rollback.log 2>&1 || { cat /tmp/rollback.log; fail "rolling back to $PREV is not satisfiable"; }
  rm -f /etc/apt/sources.list.d/pikko-prev.list
else
  echo "rollback check: no previous release debs in /prev-debs (the first release with this set), skipped"
fi
apt-get update -qq >/dev/null

# 6. The converted-machine set installs together and leaves os-release alone.
before="$(sha256sum /etc/os-release | cut -d' ' -f1)"
link_before="$(readlink /etc/os-release || true)"
debs=()
for p in $SET10; do debs+=("$(deb_of "$p")"); done
apt-get install -y -qq "${debs[@]}" >/tmp/install.log 2>&1 || { cat /tmp/install.log; fail "installing the converted-machine set"; }
for p in $SET10; do
  [ "$(dpkg-query -W -f='${db:Status-Status}' "$p" 2>/dev/null)" = installed ] || fail "$p is not installed"
  [ "$(dpkg-query -W -f='${Version}' "$p")" = "$VERSION" ] || fail "$p installed at another version"
done
[ "$(sha256sum /etc/os-release | cut -d' ' -f1)" = "$before" ] || fail "/etc/os-release changed"
[ "$(readlink /etc/os-release || true)" = "$link_before" ] || fail "/etc/os-release link changed"
for p in $SET10; do
  if dpkg -L "$p" | grep -E '^/home(/|$)' >/dev/null; then fail "dpkg -L $p lists a path under /home"; fi
done

# 7. The image package changes the identity.
apt-get install -y -qq "$(deb_of pikko-os-image)" >/tmp/install-image.log 2>&1 || { cat /tmp/install-image.log; fail "installing pikko-os-image"; }
id="$(sed -n 's/^ID=//p' /etc/os-release | tr -d '"')"
[ "$id" = pikko ] || fail "ID is '$id' after pikko-os-image, wanted pikko"
if dpkg -L pikko-os-image | grep -E '^/home(/|$)' >/dev/null; then fail "dpkg -L pikko-os-image lists a path under /home"; fi

echo "RELEASE PACKAGE TEST OK"
