#!/usr/bin/env bash
# Publishes a Pikko OS release from the founder's Mac, the same things .github/workflows/release.yml
# produces, without GitHub Actions runners. DRY RUN unless --publish is given.
#
#   os/release/local-release.sh VERSION [options]       VERSION is X.Y.Z (or vX.Y.Z), the workspace version
#   os/release/local-release.sh --rephase [options]     re-sign the apt site so phases grow (phase.yml's job)
#
#   --publish            really publish (see "Publishing" below). Never implied.
#   --out DIR            where everything is built (default ~/pikko-releases/vVERSION)
#   --debs-from DIR      use the .deb files already in DIR (one flat folder) instead of building them
#   --amd64-only         skip the native arm64 debs (the apt site then has no arm64 binaries)
#   --no-iso             do not build the ISO even if the image key exists
#   --mac                also build the two Mac tarballs (cargo, rustup targets needed), as build-macos does
#   --immediate          release notes start with "Phasing: immediate" (100% at once)
#   --allow-no-keyring   dry run only: continue without core/packaging/release/pikko-archive-keyring.gpg
#
# Steps (each mirrors a release.yml job): tag check, keyring check, debs (release-resumable.sh, amd64
# under Rosetta and arm64 native), earlier releases phase-fetched into the pool, apt site indexed
# (build-apt-site.sh, in an Ubuntu tools container because the Mac has no apt-ftparchive), signed with the
# key in the local GPG keyring (sign-local.sh; the secret key never leaves gpg), verified
# (verify-apt-site.sh), ISO built and minisign-signed when the image key exists, then the publish plan.
# Docker only runs through ~/code/pikko-remote-tests/tools/local-slot.sh. Not reproduced here: the
# cargo test/clippy jobs, the fidelity gate, the prev-debs rollback test and the boot screenshots.
#
# Environment:
#   PIKKO_APT_GPG_KEY_ID    key in the local keyring (default: "Pikko OS Archive Signing Key")
#   PIKKO_IMAGE_KEY_FILE    unencrypted minisign secret key (default ~/.config/pikko/pikko-image.key);
#                           also needs os/keys/pikko-image.pub in the repo. Missing: ISO is skipped.
#   PIKKO_RELEASE_REPO      default plutos-operating-system/plutos-os
#
# Publishing (--publish only; asks you to type the tag first):
#   1. apt site -> branch gh-pages of the repo (one orphan commit, force-pushed), served by GitHub Pages
#      (needs the one-time Pages setting in docs below). Full releases only.
#   2. gh release create vVERSION with the debs, Mac tarballs, and the ISO + SHA256SUMS + .minisig.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
RELDIR="$REPO/core/packaging/release"
SLOT="${PIKKO_LOCAL_SLOT:-$HOME/code/pikko-remote-tests/tools/local-slot.sh}"
SLUG="${PIKKO_RELEASE_REPO:-plutos-operating-system/plutos-os}"
KEY_NAME="${PIKKO_APT_GPG_KEY_ID:-Pikko OS Archive Signing Key}"
IMG_KEY_FILE="${PIKKO_IMAGE_KEY_FILE:-$HOME/.config/pikko/pikko-image.key}"
TOOLS=pikko-release-tools
KEYRING_REL=core/packaging/release/pikko-archive-keyring.gpg

die() { echo "local-release: $*" >&2; exit 1; }
say() { echo "==> $*"; }
usage() { sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

VERSION="" DEBS_FROM="" OUT="" PUBLISH=0 AMD64_ONLY=0 ISO=1 MAC=0 IMMEDIATE=0 NOKEYRING=0 REPHASE=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --publish) PUBLISH=1 ;;
    --out) [ "$#" -ge 2 ] || usage; OUT="$2"; shift ;;
    --debs-from) [ "$#" -ge 2 ] || usage; DEBS_FROM="$(cd "$2" && pwd)"; shift ;;
    --amd64-only) AMD64_ONLY=1 ;;
    --no-iso) ISO=0 ;;
    --mac) MAC=1 ;;
    --immediate) IMMEDIATE=1 ;;
    --allow-no-keyring) NOKEYRING=1 ;;
    --rephase) REPHASE=1 ;;
    -h | --help) usage ;;
    -*) usage ;;
    *) [ -z "$VERSION" ] || usage; VERSION="${1#v}" ;;
  esac
  shift
done
[ "$REPHASE" = 1 ] && [ -n "$VERSION" ] && die "--rephase takes no VERSION (it uses the newest full release)"
[ "$REPHASE" = 1 ] || [ -n "$VERSION" ] || usage
[ "$PUBLISH" = 0 ] || [ "$NOKEYRING" = 0 ] || die "--allow-no-keyring is for dry runs only"
[ -x "$SLOT" ] || die "the slot script is missing: $SLOT"
command -v docker >/dev/null || die "docker is not installed"
command -v gpg >/dev/null || die "gpg is not installed"
command -v gh >/dev/null || die "gh is not installed"

slot() { local label="$1"; shift; "$SLOT" "$label" -- "$@"; }
gh_token() { gh auth token 2>/dev/null || true; }

PRERELEASE=false
if [ "$REPHASE" = 0 ]; then
  say "Tag check (check-tag.sh)"
  chk="$(sh "$RELDIR/check-tag.sh" "v$VERSION" "$REPO/core/Cargo.toml")" || die "tag check failed"
  PRERELEASE="$(printf '%s\n' "$chk" | sed -n 's/^prerelease=//p')"
  [ -n "$PRERELEASE" ] || die "check-tag.sh gave no prerelease value"
  sh "$RELDIR/release-kind.sh" "$PRERELEASE" >/dev/null
  echo "version $VERSION, prerelease=$PRERELEASE"
fi
[ -n "$OUT" ] || OUT="$HOME/pikko-releases/${VERSION:+v}${VERSION:-rephase}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
echo "output folder: $OUT"

# The apt site's PUBLIC keyring: a full release cannot go out without it (release.yml, job build).
KEYRING=""
if [ "$REPHASE" = 0 ]; then
  if [ -s "$REPO/$KEYRING_REL" ]; then
    KEYRING="$KEYRING_REL"
  elif [ "$PRERELEASE" = true ]; then
    echo "No keyring committed: pikko-os-image ships its apt source disabled (pre-release only)."
  elif [ "$NOKEYRING" = 1 ]; then
    echo "WARNING: no keyring committed; pikko-os-image will ship its apt source disabled. Dry run only."
  else
    die "$KEYRING_REL is missing: a full release's pikko-os-image would ship with its apt source off (commit the public keyring published on the apt site)."
  fi
fi

# The apt signing key (full releases and --rephase), by name, in the local keyring.
APT_FPR=""
if [ "$PRERELEASE" = false ]; then
  APT_FPR="$(gpg --batch --with-colons --list-secret-keys "$KEY_NAME" 2>/dev/null |
    awk -F: '$1=="sec"{s=1;next} $1=="fpr"&&s{print $10;s=0}')" || true
  [ -n "$APT_FPR" ] || die "no secret key named '$KEY_NAME' in the local GPG keyring (gpg --list-secret-keys). Nothing was built."
  [ "$(printf '%s\n' "$APT_FPR" | wc -l | tr -d ' ')" = 1 ] || die "more than one key matches '$KEY_NAME'; set PIKKO_APT_GPG_KEY_ID to a fingerprint"
  if [ -n "$KEYRING" ]; then
    # Read once into a variable: with pipefail, `gpg | grep -q` can fail on SIGPIPE after a match
    # and silently skip the secret-key refusal.
    shown="$(gpg --show-keys --with-colons "$REPO/$KEYRING")" || die "gpg cannot read $KEYRING"
    case "$shown" in sec:* | *"
sec:"*) die "$KEYRING contains a SECRET key. Remove it from the repo now." ;; esac
    printf '%s\n' "$shown" | awk -F: '$1=="fpr"{print $10}' | grep -x "$APT_FPR" >/dev/null ||
      die "the committed keyring does not contain the signing key '$KEY_NAME': installed systems would reject the site"
  fi
fi

tools_image() {
  say "Tools image ($TOOLS)"
  slot "pikko release: tools image" docker build -q -t "$TOOLS" - <<'DOCKER' >/dev/null
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends apt-utils gnupg gpgv dpkg minisign gh jq curl ca-certificates git coreutils && rm -rf /var/lib/apt/lists/*
DOCKER
}
# tools LABEL SCRIPT: runs SCRIPT (sh) in the tools container with the repo at /src (read-only) and OUT at /out.
tools() {
  slot "pikko release: $1" docker run --rm -v "$REPO:/src:ro" -v "$OUT:/out" \
    -e GH_TOKEN -e GITHUB_REPOSITORY="$SLUG" -e PIKKO_APT_STAGE -e PIKKO_IMAGE_SIGNING_KEY -e VERSION="$VERSION" \
    "$TOOLS" sh -ec "$2"
}

build_debs() {
  if [ -n "$DEBS_FROM" ]; then
    say "Debs: using $DEBS_FROM"
    rm -rf "$OUT/debs"; mkdir -p "$OUT/debs" "$OUT/debs-amd64"
    cp "$DEBS_FROM"/*.deb "$OUT/debs/"
    cp "$DEBS_FROM"/*_amd64.deb "$DEBS_FROM"/*_all.deb "$OUT/debs-amd64/" 2>/dev/null || true
    return 0
  fi
  say "Debs (release-resumable.sh)"
  rm -rf "$OUT/debs" "$OUT/debs-amd64" "$OUT/debs-arm64"
  mkdir -p "$OUT/debs-amd64" "$OUT/debs"
  PIKKO_APT_KEYRING_FILE="$KEYRING" slot "pikko release $VERSION: amd64 debs" \
    "$REPO/os/docker/release-resumable.sh" "$VERSION" "$OUT/debs-amd64" --platform linux/amd64
  cp "$OUT"/debs-amd64/*.deb "$OUT/debs/"
  if [ "$AMD64_ONLY" = 0 ]; then
    mkdir -p "$OUT/debs-arm64"
    PIKKO_APT_KEYRING_FILE="$KEYRING" slot "pikko release $VERSION: arm64 debs" \
      "$REPO/os/docker/release-resumable.sh" "$VERSION" "$OUT/debs-arm64"
    # One copy of the Architecture: all packages, from the amd64 leg.
    for d in "$OUT"/debs-arm64/*.deb; do case "$d" in *_all.deb) ;; *) cp "$d" "$OUT/debs/" ;; esac; done
  fi
  ls -1 "$OUT/debs"
}

build_mac() {
  say "Mac tarballs"
  mkdir -p "$OUT/mac"
  ( cd "$REPO/core" && for target in aarch64-apple-darwin x86_64-apple-darwin; do
      cargo build --release --locked --workspace --target "$target"
      stage="$(mktemp -d)"
      cp "target/$target/release/agentd" "target/$target/release/pikko" README.md ../LICENSE "$stage/"
      tar -C "$stage" -czf "$OUT/mac/pikko-$VERSION-$target.tar.gz" .
      rm -rf "$stage"
    done )
  ( cd "$OUT/mac" && shasum -a 256 ./*.tar.gz | tee SHA256SUMS-macos.txt )
}

# The pool (this release + the previous two), the percent table, the index, the signature, the check.
build_site() { # LOCAL=yes|no
  say "Apt site: pool and phases"
  rm -rf "$OUT/site"; : > "$OUT/phase-table"
  local token; token="$(gh_token)"
  [ -n "$token" ] || { [ "$PUBLISH" = 0 ] || die "gh is not logged in"; echo "WARNING: gh is not logged in, so earlier releases are not fetched (dry run)."; }
  local pool=/out/site/pool/main/p/pikko rel=/src/core/packaging/release
  if [ "$1" = yes ]; then
    GH_TOKEN="$token" tools "pool and phases" "
      mkdir -p $pool; cp /out/debs/*.deb $pool/
      sh $rel/phase-fetch.sh --debs /out/phase-table \"\$(sh $rel/phase-percent.sh 0)\" /out/debs/*.deb
      if [ -n \"\${GH_TOKEN:-}\" ]; then
        tags=\$(gh release list --repo \"\$GITHUB_REPOSITORY\" --exclude-drafts --exclude-pre-releases --limit 20 --json tagName --jq '.[].tagName' | grep -vxF \"v\$VERSION\" | head -n 2 || true)
        [ -n \"\$tags\" ] || echo 'No earlier releases yet, so the pool has only v'\"\$VERSION\"
        [ -z \"\$tags\" ] || sh $rel/phase-fetch.sh $pool /out/phase-table \$tags
      fi
      ls -1 $pool; cat /out/phase-table"
  else
    [ -n "$token" ] || die "--rephase needs gh to be logged in"
    GH_TOKEN="$token" tools "pool and phases" "
      tags=\$(gh release list --repo \"\$GITHUB_REPOSITORY\" --exclude-drafts --exclude-pre-releases --limit 20 --json tagName --jq '.[].tagName' | head -n 3)
      [ -n \"\$tags\" ] || { echo 'There is no full release yet, so there is nothing to phase.' >&2; exit 3; }
      echo \"\$tags\" | head -n 1 > /out/latest-tag
      sh $rel/phase-fetch.sh $pool /out/phase-table \$tags
      cat /out/phase-table" || die "nothing to phase"
    VERSION="$(sed 's/^v//' "$OUT/latest-tag")"
  fi
  say "Apt site: index (build-apt-site.sh)"
  PIKKO_APT_STAGE=index tools "index" "sh $rel/build-apt-site.sh /out/site /out/site/pool /out/phase-table"
  say "Apt site: sign with the local key (you may be asked for the key's passphrase by gpg)"
  sh "$RELDIR/sign-local.sh" "$OUT/site" "$APT_FPR"
  : > "$OUT/site/.nojekyll"
  say "Apt site: verify (verify-apt-site.sh)"
  tools "verify" "sh $rel/verify-apt-site.sh /out/site /out/site/pikko-archive-keyring.gpg --require-version \"\$VERSION\""
  if [ -n "$KEYRING" ] && ! cmp -s "$OUT/site/pikko-archive-keyring.gpg" "$REPO/$KEYRING"; then
    echo "note: the site's exported keyring differs byte-for-byte from the committed one (same key is checked above)."
  fi
}

build_iso() {
  [ "$ISO" = 1 ] || { echo "ISO: skipped (--no-iso)"; return 0; }
  [ "$PRERELEASE" = false ] || { echo "ISO: skipped (pre-release)"; return 0; }
  [ -s "$REPO/os/keys/pikko-image.pub" ] || { echo "ISO: skipped (os/keys/pikko-image.pub is not committed)"; return 0; }
  [ -s "$IMG_KEY_FILE" ] || { echo "ISO: skipped (no image signing key at $IMG_KEY_FILE)"; return 0; }
  say "ISO (build-iso.sh, trim 1..4) "
  local work="$OUT/os-work" limit=2000000000 k rc iso
  rm -rf "$work"; mkdir -p "$work/debs" "$work/iso"
  cp "$OUT"/debs-amd64/*.deb "$work/debs/"
  iso="$work/iso/pikko-os-$VERSION-amd64.iso"
  for k in 1 2 3 4; do
    rm -f "$work"/iso/*; rc=0
    OS_WORK="$work" slot "pikko release $VERSION: ISO trim $k" \
      "$REPO/os/docker/os-run.sh" --privileged os/image/build-iso.sh --local-debs /work/debs --out /work/iso --version "$VERSION" --trim-upto "$k" || rc=$?
    [ "$rc" != 0 ] || break
    if [ -s "$iso" ] && [ "$(stat -f %z "$iso")" -ge "$limit" ] && [ "$k" -lt 4 ]; then echo "ISO over $limit bytes; one more trim step"; continue; fi
    die "the image build failed (trim steps 1..$k), or the ISO is still over $limit bytes"
  done
  [ -s "$iso" ] || die "no ISO was produced"
  say "ISO: sign the checksums and verify (sign.sh)"
  PIKKO_IMAGE_SIGNING_KEY="$(cat "$IMG_KEY_FILE")" tools "sign ISO" \
    "sh /src/os/image/sign.sh /out/os-work/iso && sh /src/os/image/sign.sh --verify /src/os/keys/pikko-image.pub /out/os-work/iso"
  rm -rf "$OUT/iso"; mkdir -p "$OUT/iso"
  cp "$work/iso/pikko-os-$VERSION-amd64.iso" "$work/iso/SHA256SUMS" "$work/iso/SHA256SUMS.minisig" "$OUT/iso/"
  ISO_BUILT=1
}

NOTES_FULL="Ubuntu: sudo apt install pikko (see the README). Mac: brew install plutos-operating-system/plutos/pikko. Contains the Plutos AI core (agentd) and the pikko command. pikko-os is a metapackage that brings in every part of Plutos OS at one version; it changes nothing until you run pikko-convert. Plutos now updates itself automatically. If you installed 0.2.x, update once by hand (sudo apt update && sudo apt upgrade, or brew update && brew upgrade pikko) to start getting updates automatically."
NOTES_PRE="Pre-release for testing: not in the apt repository or the Homebrew tap, and never installed automatically."

ISO_BUILT=0
tools_image
if [ "$REPHASE" = 1 ]; then
  build_site no
else
  build_debs
  [ "$MAC" = 0 ] || build_mac
  [ "$PRERELEASE" = true ] || build_site yes
  build_iso
fi

# ---- the publish plan (and, with --publish, the publish) ----
TAG="v$VERSION"
ASSETS=()
if [ "$REPHASE" = 0 ]; then
  for f in "$OUT"/debs/*.deb "$OUT"/mac/*.tar.gz "$OUT"/mac/SHA256SUMS-macos.txt; do [ -f "$f" ] && ASSETS+=("$f"); done
  if [ "$ISO_BUILT" = 1 ]; then for f in "$OUT"/iso/*; do ASSETS+=("$f"); done; fi
fi
KIND="$(sh "$RELDIR/release-kind.sh" "$PRERELEASE")"
NOTES="$NOTES_FULL"; [ "$PRERELEASE" = false ] || NOTES="$NOTES_PRE"
[ "$IMMEDIATE" = 0 ] || NOTES="Phasing: immediate
$NOTES"
PAGES_SITE=0; [ "$PRERELEASE" = true ] || PAGES_SITE=1

plan() {
  echo
  echo "================ PUBLISH PLAN ($([ "$PUBLISH" = 1 ] && echo LIVE || echo DRY RUN: nothing is published)) ================"
  if [ "$PAGES_SITE" = 1 ]; then
    echo "1. apt site  $OUT/site  ($(du -sh "$OUT/site" | cut -f1), $(find "$OUT/site" -type f | wc -l | tr -d ' ') files)"
    echo "     -> one orphan commit force-pushed to branch gh-pages of github.com/$SLUG"
    echo "     -> served at https://${SLUG%%/*}.github.io/${SLUG##*/}/ (Pages source must be gh-pages; see one-time setup)"
  else
    echo "1. apt site: none (pre-release: not in the apt repository)"
  fi
  if [ "$REPHASE" = 0 ]; then
    echo "2. gh release create $TAG --repo $SLUG $KIND   (target: this checkout's commit, or the existing tag)"
    for f in "${ASSETS[@]}"; do printf '     %s  (%s)\n' "$(basename "$f")" "$(du -h "$f" | cut -f1)"; done
    [ "$ISO_BUILT" = 1 ] || echo "     (no ISO: skipped, see above)"
  else
    echo "2. no GitHub release (rephase only changes the apt site)"
  fi
  echo "==========================================================================================="
}

# Pages limits: 100 MB per file in git, about 1 GB per site.
if [ "$PAGES_SITE" = 1 ]; then
  big="$(find "$OUT/site" -type f -size +95M | head -n 3)"
  [ -z "$big" ] || echo "WARNING: files over 95 MB cannot be pushed to gh-pages: $big"
fi
plan
if [ "$PUBLISH" = 0 ]; then
  echo "Dry run finished. Re-run with --publish to publish exactly this."
  exit 0
fi

# ---- --publish ----
[ -t 0 ] || die "--publish needs a terminal: you confirm it yourself"
gh auth status >/dev/null 2>&1 || die "gh is not logged in"
[ -z "${big:-}" ] || die "a file is over 95 MB; cannot publish to gh-pages"
printf 'Type %s to publish the plan above to %s: ' "$TAG" "$SLUG"
read -r answer
[ "$answer" = "$TAG" ] || die "not confirmed; nothing was published"

if [ "$PAGES_SITE" = 1 ]; then
  say "Publishing the apt site to gh-pages"
  tmp="$(mktemp -d)"
  cp -R "$OUT/site/." "$tmp/"
  ( cd "$tmp" && git init -q -b gh-pages && git add -A &&
    git -c user.name="Pikko release" -c user.email="release@pikko.invalid" commit -q -m "apt site for $TAG" &&
    git -c credential.helper='!gh auth git-credential' push --force "https://github.com/$SLUG.git" gh-pages:gh-pages )
  rm -rf "$tmp"
fi
if [ "$REPHASE" = 0 ]; then
  say "Creating the GitHub release $TAG"
  target=()
  if ! git -C "$REPO" ls-remote --exit-code --tags "https://github.com/$SLUG.git" "refs/tags/$TAG" >/dev/null 2>&1; then
    git -C "$REPO" branch -r --contains HEAD | grep -q . || die "HEAD is not on the remote; push your branch first (the tag needs a commit GitHub has)"
    target=(--target "$(git -C "$REPO" rev-parse HEAD)")
  fi
  gh release create "$TAG" "${ASSETS[@]}" --repo "$SLUG" --title "Plutos $TAG" "$KIND" ${target[@]+"${target[@]}"} --notes "$NOTES"
fi
say "Published."
