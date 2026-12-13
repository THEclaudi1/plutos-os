#!/bin/sh
# Signs an apt site's dists/stable/Release with a secret key that is already in the
# local GPG keyring (the founder's Mac). Nothing secret is exported, printed or copied:
# gpg signs through its own agent, and only the PUBLIC key is written to the site.
#   sign-local.sh SITE_DIR KEY    (KEY: a fingerprint, key id, or the exact key name)
# Fails if KEY matches no secret key or more than one.
set -eu
[ "$#" -eq 2 ] || { echo "usage: sign-local.sh SITE_DIR KEY" >&2; exit 2; }
site=$(cd "$1" && pwd)
key=$2
[ -s "$site/dists/stable/Release" ] || { echo "sign-local: no dists/stable/Release in $site" >&2; exit 1; }
fprs=$(gpg --batch --with-colons --list-secret-keys "$key" 2>/dev/null | awk -F: '$1 == "sec" { s = 1; next } $1 == "fpr" && s { print $10; s = 0 }')
[ -n "$fprs" ] || { echo "sign-local: no secret key matches '$key' in the local GPG keyring" >&2; exit 1; }
[ "$(printf '%s\n' "$fprs" | wc -l | tr -d ' ')" = 1 ] || { echo "sign-local: '$key' matches more than one secret key; pass a fingerprint" >&2; exit 1; }
GPG_TTY=${GPG_TTY:-$(tty 2>/dev/null || true)}
export GPG_TTY
cd "$site"
for suite in stable testing; do
    [ -s "dists/$suite/Release" ] || continue
    gpg --batch --yes --local-user "$fprs" --armor --detach-sign -o "dists/$suite/Release.gpg" "dists/$suite/Release"
    gpg --batch --yes --local-user "$fprs" --clearsign -o "dists/$suite/InRelease" "dists/$suite/Release"
done
gpg --batch --yes --export "$fprs" > pikko-archive-keyring.gpg
echo "sign-local: signed with key $(printf '%s' "$fprs" | tail -c 16)"
