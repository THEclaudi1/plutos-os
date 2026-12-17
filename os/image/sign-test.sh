#!/bin/sh
# Test for sign.sh, with a THROWAWAY minisign key pair made here (never a real key):
#   sh os/image/sign-test.sh
#   sign_test_detects_flipped_byte, sign_test_refuses_without_key, sign_test_wrong_key_fails
# Needs minisign. Writes only under a temporary directory.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sign="$here/sign.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*"; exit 1; }
command -v minisign >/dev/null 2>&1 || fail "minisign is not installed"

# Throwaway pairs (no password) and a stand-in ISO directory.
minisign -G -W -f -p "$work/a.pub" -s "$work/a.key" >/dev/null 2>&1 || fail "could not make the throwaway key"
minisign -G -W -f -p "$work/b.pub" -s "$work/b.key" >/dev/null 2>&1 || fail "could not make the second throwaway key"
iso="$work/out"
mkdir "$iso"
head -c 300000 /dev/urandom >"$iso/pikko-os-0.0.0-amd64.iso"
(cd "$iso" && { if command -v sha256sum >/dev/null 2>&1; then sha256sum pikko-os-0.0.0-amd64.iso; else shasum -a 256 pikko-os-0.0.0-amd64.iso; fi; } >SHA256SUMS)

# Without the secret, nothing is signed.
if env -u PIKKO_IMAGE_SIGNING_KEY sh "$sign" "$iso" >/dev/null 2>&1; then fail "sign_test_refuses_without_key: signed without a key"; fi
[ ! -e "$iso/SHA256SUMS.minisig" ] || fail "sign_test_refuses_without_key: a signature exists"

PIKKO_IMAGE_SIGNING_KEY=$(cat "$work/a.key") sh "$sign" "$iso" >"$work/sign.out" 2>&1 || fail "signing failed: $(cat "$work/sign.out")"
if grep -qF "$(sed -n 2p "$work/a.key")" "$work/sign.out"; then fail "the signing output shows the key"; fi
sh "$sign" --verify "$work/a.pub" "$iso" >/dev/null 2>&1 || fail "a good image does not verify"

# The signature belongs to one key only.
if sh "$sign" --verify "$work/b.pub" "$iso" >/dev/null 2>&1; then fail "sign_test_wrong_key_fails: verified with another key"; fi

# One flipped byte in the ISO is caught.
first=$(head -c 1 "$iso/pikko-os-0.0.0-amd64.iso" | od -An -tu1 | tr -d ' ')
flipped=$(( (first + 1) % 256 ))
printf "$(printf '\\%03o' "$flipped")" | dd of="$iso/pikko-os-0.0.0-amd64.iso" bs=1 count=1 conv=notrunc 2>/dev/null
if sh "$sign" --verify "$work/a.pub" "$iso" >/dev/null 2>&1; then fail "sign_test_detects_flipped_byte: a changed ISO still verifies"; fi

# A changed SHA256SUMS is caught by the signature itself.
(cd "$iso" && { if command -v sha256sum >/dev/null 2>&1; then sha256sum pikko-os-0.0.0-amd64.iso; else shasum -a 256 pikko-os-0.0.0-amd64.iso; fi; } >SHA256SUMS)
if sh "$sign" --verify "$work/a.pub" "$iso" >/dev/null 2>&1; then fail "a rewritten SHA256SUMS still verifies"; fi
echo "SIGN TEST OK"
