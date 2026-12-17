#!/usr/bin/env bash
# Builds the SP6 packages, all at one version (plan R6, R14; Task 17), in the build role:
#   os/docker/os-run.sh os/packaging/build-debs.sh [--arch amd64|arm64] OUTDIR
#   pikko-convert            per-architecture, cargo-deb (metadata in os/convert/Cargo.toml)
#   pikko-system, pikko-live per-architecture, dpkg-deb from control.in + install.list
#   pikko-os, pikko-os-image arch-all, dpkg-deb
# PIKKO_VERSION (from the release tag) defaults to 0.0.0~dev. --arch defaults to the
# build machine's and must equal it: there is no cross build here (an arm64 set is
# built on an arm64 machine).
# PIKKO_APT_KEYRING: the Pikko apt site's public keyring (the release's
# site/pikko-archive-keyring.gpg). Without it pikko-os-image ships pikko.sources
# with "Enabled: no" (a development build); the image tests fail on that when
# IMAGE_REQUIRE_SITE_KEY=1.
# install.list lines: <built path, relative to os/> <installed path> <mode>; mode
# "link" makes a symlink to the first column; "tree" copies the directory named in the first
# column (its files keep their modes); @NAME@ in the first column is the value
# of $NAME (the line is left out when it is empty). Files under etc/ are conffiles.
set -euo pipefail

usage() { echo "usage: build-debs.sh [--arch amd64|arm64] OUTDIR" >&2; exit 2; }
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OS="$(cd "$HERE/.." && pwd)"
HOST_ARCH="$(dpkg --print-architecture)"
ARCH="$HOST_ARCH"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --arch) [ "$#" -ge 2 ] || usage; ARCH="$2"; shift 2 ;;
    -*) usage ;;
    *) break ;;
  esac
done
[ "$#" -eq 1 ] || usage
case "$ARCH" in amd64 | arm64) ;; *) usage ;; esac
[ "$ARCH" = "$HOST_ARCH" ] || { echo "build-debs: --arch $ARCH needs an $ARCH build machine (this one is $HOST_ARCH)" >&2; exit 2; }
VERSION="${PIKKO_VERSION:-0.0.0~dev}"
case "$VERSION" in
  *[!A-Za-z0-9.+~-]* | "" | [!0-9]*) echo "build-debs: bad version: $VERSION" >&2; exit 2 ;;
esac
# os-release(5) VERSION_ID: only 0-9, a-z, ".", "_", "-" (0.1.0~preview2 -> 0.1.0).
VERSION_ID="$(printf '%s' "$VERSION" | tr 'A-Z' 'a-z' | sed 's/[^0-9a-z._-].*//')"
mkdir -p "$1"
OUT="$(cd "$1" && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

# GNU tar under amd64 emulation on an Apple-silicon host cannot create or stat nested
# paths ("Function not implemented"); true only there, never on a native build machine.
tar_is_broken() {
  local d rc=0
  d="$(mktemp -d)"
  { mkdir -p "$d/x/y" && tar -cf "$d/x.tar" -C "$d" x && mkdir "$d/z" && tar -C "$d/z" -xf "$d/x.tar"; } 2>/dev/null || rc=$?
  rm -rf "$d"
  [ "$rc" != 0 ]
}

# dpkg-deb --build; only where tar is broken by emulation, the same deb assembled by hand.
deb_build() { # STAGING DEB
  local s="$1" deb="$2" w
  if dpkg-deb --build --root-owner-group -Zxz "$s" "$deb" >/dev/null 2>"$T/dpkg-deb.err"; then return 0; fi
  if ! tar_is_broken; then
    cat "$T/dpkg-deb.err" >&2
    return 1
  fi
  rm -f "$deb"
  w="$(mktemp -d)"
  printf '2.0\n' >"$w/debian-binary"
  tar -C "$s/DEBIAN" --owner=0 --group=0 --numeric-owner -czf "$w/control.tar.gz" .
  tar -C "$s" --exclude=./DEBIAN --owner=0 --group=0 --numeric-owner -cJf "$w/data.tar.xz" .
  (cd "$w" && ar rc "$deb" debian-binary control.tar.gz data.tar.xz)
  rm -rf "$w"
  dpkg-deb -I "$deb" >/dev/null || { cat "$T/dpkg-deb.err" >&2; return 1; }
}

# Shared-library Depends of the ELF files in a staging tree (empty when there are none).
shlibs_of() { # STAGING
  local s="$1" elfs=() f d
  while IFS= read -r -d '' f; do
    file -b "$f" | grep -q '^ELF' && elfs+=("$f")
  done < <(find "$s" -path "$s/DEBIAN" -prune -o -type f -perm -u+x -print0)
  [ "${#elfs[@]}" -gt 0 ] || return 0
  d="$(mktemp -d)"
  mkdir -p "$d/debian"
  printf 'Source: pikko-os\n\nPackage: pikko-shlibs\nArchitecture: any\n' >"$d/debian/control"
  (cd "$d" && dpkg-shlibdeps -O "${elfs[@]}" 2>/dev/null) | sed -n 's/^shlibs:Depends=//p'
  rm -rf "$d"
}

# Mozilla's key must be the one whose fingerprint is pinned in the repository.
verify_mozilla_key() {
  local want got
  want="$(tr -d '[:space:]' <"$OS/image/apt/mozilla.fingerprint")"
  mkdir -p "$T/gnupg"
  chmod 700 "$T/gnupg"
  got="$(GNUPGHOME="$T/gnupg" gpg --batch --with-colons --show-keys "$OS/image/apt/packages.mozilla.org.asc" 2>/dev/null |
    awk -F: '/^fpr:/ { print $10; exit }')"
  [ -n "$want" ] && [ "$got" = "$want" ] || { echo "build-debs: Mozilla key fingerprint is '$got', pinned '$want'" >&2; exit 1; }
}

# Stage and build one dpkg-deb package from os/packaging/PKG/{control.in,install.list}.
build_listed() { # PKG ARCH(all|amd64|arm64)
  local pkg="$1" arch="$2" s="$T/$1" src dst mode var val shl deb
  rm -rf "$s"
  mkdir -p "$s/DEBIAN"
  while read -r src dst mode; do
    case "$src" in "" | \#*) continue ;; esac
    [ -n "$mode" ] || { echo "build-debs: $pkg/install.list: bad line: $src $dst" >&2; exit 1; }
    case "$src" in
      @*@)
        var="${src#@}"
        var="${var%@}"
        val="${!var:-}"
        [ -n "$val" ] || continue
        [ -f "$val" ] || { echo "build-debs: $var=$val is not a file" >&2; exit 1; }
        src="$val"
        ;;
      /*) [ "$mode" = link ] || { echo "build-debs: absolute source $src needs mode link" >&2; exit 1; } ;;
      *) src="$OS/$src" ;;
    esac
    if [ -n "${OVERRIDE[$dst]:-}" ]; then src="${OVERRIDE[$dst]}"; fi
    mkdir -p "$s/$(dirname "$dst")"
    if [ "$mode" = link ]; then
      ln -sfn "$src" "$s/$dst"
      continue
    fi
    if [ "$mode" = tree ]; then
      [ -d "$src" ] || { echo "build-debs: $pkg: $src is not a directory (build it first)" >&2; exit 1; }
      mkdir -p "$s/$dst"
      cp -R "$src/." "$s/$dst/"
      continue
    fi
    [ -e "$src" ] || { echo "build-debs: $pkg: $src does not exist (build it first)" >&2; exit 1; }
    if grep -Iq '@VERSION' "$src" 2>/dev/null; then
      sed -e "s/@VERSION@/$VERSION/g" -e "s/@VERSION_ID@/$VERSION_ID/g" "$src" >"$s/$dst"
    else
      cp "$src" "$s/$dst"
    fi
    chmod "$mode" "$s/$dst"
  done <"$OS/packaging/$pkg/install.list"
  find "$s" -type d -exec chmod 755 {} +
  shl="$(shlibs_of "$s")"
  sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$arch/g" -e "s/@SHLIBS@/$shl/g" "$OS/packaging/$pkg/control.in" |
    grep -v '^Depends: *$' >"$s/DEBIAN/control"
  echo "Installed-Size: $(du -sk --exclude=DEBIAN "$s" | cut -f1)" >>"$s/DEBIAN/control"
  if [ -d "$s/etc" ]; then (cd "$s" && find etc -type f | sed 's|^|/|' | sort) >"$s/DEBIAN/conffiles"; fi
  for m in preinst postinst prerm postrm; do
    if [ -f "$OS/packaging/$pkg/$m" ]; then install -m 755 "$OS/packaging/$pkg/$m" "$s/DEBIAN/$m"; fi
  done
  deb="$OUT/${pkg}_${VERSION}_${arch}.deb"
  deb_build "$s" "$deb"
  echo "built $deb"
}

verify_mozilla_key

# pikko-os-image: without the site key the Pikko source is shipped disabled.
declare -A OVERRIDE=()
if [ -z "${PIKKO_APT_KEYRING:-}" ]; then
  echo "build-debs: PIKKO_APT_KEYRING is not set: pikko.sources ships with 'Enabled: no' (development build)" >&2
  { cat "$OS/packaging/pikko-os-image/pikko.sources"
    echo "# Built without the Plutos site key, so this source is off; a release build carries the key."
    echo "Enabled: no"; } >"$T/pikko.sources"
  OVERRIDE[etc/apt/sources.list.d/pikko.sources]="$T/pikko.sources"
fi

# Programs. One cargo build for the workspace; cargo-deb only packages.
(cd "$OS" && cargo build --release --locked --workspace --bins)
# The Try-mode note needs GTK 4 and gtk4-layer-shell, so it is its own crate outside the workspace.
(cd "$OS/live/pikko-live-note" && cargo build --release --locked)
(cd "$OS" && cargo deb -p pikko-convert --no-build --deb-version "$VERSION" -o "$OUT/pikko-convert_${VERSION}_${ARCH}.deb") >/dev/null
echo "built $OUT/pikko-convert_${VERSION}_${ARCH}.deb"
build_listed pikko-system "$ARCH"
# The installer's Calamares configuration, assembled from os/calamares (shipped as a tree).
bash "$OS/calamares/assemble.sh" "$OS/target/calamares-config"
build_listed pikko-live "$ARCH"
bash "$OS/packaging/pikko-os/build.sh" "$VERSION" "$OUT"
build_listed pikko-os-image all
