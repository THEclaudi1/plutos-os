#!/usr/bin/env bash
# Make-USB tool end to end (plan Task 35). Build role:
#   os/docker/os-run.sh os/docker/usb-tests/t_write.sh
# Builds pikko-usb with the test hooks, signs a 64 MB test image with a throwaway minisign key,
# writes it onto a plain file standing in for a stick, and compares sha256. Also checks the
# refusals: damaged image, wrong signature, wrong typed name, and the release build (no hooks)
# having no --allow-file. Prints USB WRITE OK only when everything passed.
set -uo pipefail
[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh (build role)" >&2; exit 1; }
command -v minisign >/dev/null || { echo "FAIL t_write: minisign missing in the rig"; exit 1; }
FAILS=0
ok() { echo "$1: ok"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }
sum() { sha256sum "$1" | cut -d' ' -f1; }

cd /src/os || exit 1
cargo build -q -p pikko-usbtool --features test-hooks 2>&1 | tail -5
HOOK=/src/os/target/debug/pikko-usb
cp "$HOOK" /tmp/pikko-usb-hooks
cargo build -q -p pikko-usbtool 2>&1 | tail -5
REL=/src/os/target/debug/pikko-usb
[ -x /tmp/pikko-usb-hooks ] && [ -x "$REL" ] || { echo "FAIL t_write: build failed"; exit 1; }
HOOK=/tmp/pikko-usb-hooks

W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT
ISO="$W/pikko-os-0.0.0-amd64.iso"
head -c 64000000 /dev/urandom >"$ISO"
(cd "$W" && sha256sum pikko-os-0.0.0-amd64.iso >SHA256SUMS)
# Throwaway key pair, no password, never leaves $W.
minisign -G -W -p "$W/k.pub" -s "$W/k.key" -f >/dev/null 2>&1 || { echo "FAIL t_write: minisign -G"; exit 1; }
minisign -S -s "$W/k.key" -m "$W/SHA256SUMS" -x "$W/SHA256SUMS.minisig" >/dev/null 2>&1 </dev/null || { echo "FAIL t_write: minisign -S"; exit 1; }
EXPECT="$(sum "$ISO")"

STICK="$W/stick.img"
fresh_stick() { head -c 70000000 /dev/zero >"$STICK"; }

# 1. A good image goes onto the stick byte for byte (the first 64 MB equal the image).
fresh_stick
before_tail="$(tail -c 6000000 "$STICK" | sha256sum | cut -d' ' -f1)"
printf 'stick.img\n' | "$HOOK" --allow-file --pubkey "$W/k.pub" --write "$ISO" "$STICK" >"$W/o1" 2>&1
rc=$?
got="$(head -c 64000000 "$STICK" | sha256sum | cut -d' ' -f1)"
after_tail="$(tail -c 6000000 "$STICK" | sha256sum | cut -d' ' -f1)"
if [ "$rc" = 0 ] && [ "$got" = "$EXPECT" ] && [ "$before_tail" = "$after_tail" ] && grep -q "read back and matches" "$W/o1"; then
  ok write_matches_sha256
else
  bad write_matches_sha256 "rc=$rc got=$got want=$EXPECT"; cat "$W/o1"
fi

# 2. A damaged image is refused and the stick is untouched.
fresh_stick
z0="$(sum "$STICK")"
cp "$ISO" "$W/bad.iso"
mkdir "$W/dmg" && cp "$W/SHA256SUMS" "$W/SHA256SUMS.minisig" "$W/dmg/" && cp "$ISO" "$W/dmg/pikko-os-0.0.0-amd64.iso"
printf '\x01' | dd of="$W/dmg/pikko-os-0.0.0-amd64.iso" bs=1 seek=1000000 conv=notrunc 2>/dev/null
printf 'stick.img\n' | "$HOOK" --allow-file --pubkey "$W/k.pub" --write "$W/dmg/pikko-os-0.0.0-amd64.iso" "$STICK" >"$W/o2" 2>&1
rc=$?
[ "$rc" != 0 ] && [ "$(sum "$STICK")" = "$z0" ] && grep -q "damaged" "$W/o2" && ok damaged_image_refused_stick_untouched || { bad damaged_image_refused_stick_untouched "rc=$rc"; cat "$W/o2"; }

# 3. A list signed by another key is refused.
minisign -G -W -p "$W/o.pub" -s "$W/o.key" -f >/dev/null 2>&1
mkdir "$W/wrongsig" && cp "$ISO" "$W/SHA256SUMS" "$W/wrongsig/" 
minisign -S -s "$W/o.key" -m "$W/wrongsig/SHA256SUMS" -x "$W/wrongsig/SHA256SUMS.minisig" >/dev/null 2>&1 </dev/null
printf 'stick.img\n' | "$HOOK" --allow-file --pubkey "$W/k.pub" --write "$W/wrongsig/pikko-os-0.0.0-amd64.iso" "$STICK" >"$W/o3" 2>&1
rc=$?
[ "$rc" != 0 ] && [ "$(sum "$STICK")" = "$z0" ] && grep -q "not signed by Plutos" "$W/o3" && ok wrong_signature_refused || { bad wrong_signature_refused "rc=$rc"; cat "$W/o3"; }

# 4. A wrong typed name writes nothing.
printf 'wrong name\n' | "$HOOK" --allow-file --pubkey "$W/k.pub" --write "$ISO" "$STICK" >"$W/o4" 2>&1
rc=$?
[ "$rc" != 0 ] && [ "$(sum "$STICK")" = "$z0" ] && grep -q "not exactly the name" "$W/o4" && ok wrong_typed_name_writes_nothing || { bad wrong_typed_name_writes_nothing "rc=$rc"; cat "$W/o4"; }

# 5. A stick smaller than the image is refused.
head -c 1000000 /dev/zero >"$W/small.img"
s0="$(sum "$W/small.img")"
printf 'small.img\n' | "$HOOK" --allow-file --pubkey "$W/k.pub" --write "$ISO" "$W/small.img" >"$W/o5" 2>&1
rc=$?
[ "$rc" != 0 ] && [ "$(sum "$W/small.img")" = "$s0" ] && ok too_small_refused || { bad too_small_refused "rc=$rc"; cat "$W/o5"; }

# 6. The release build has no way to write to a file, and refuses block-device-less paths.
"$REL" --allow-file --write "$ISO" "$STICK" >"$W/o6" 2>&1
rc=$?
[ "$rc" = 2 ] && [ "$(sum "$STICK")" = "$z0" ] && ok release_build_has_no_allow_file || { bad release_build_has_no_allow_file "rc=$rc"; cat "$W/o6"; }
"$REL" --write "$ISO" "$STICK" </dev/null >"$W/o7" 2>&1
rc=$?
[ "$rc" != 0 ] && [ "$(sum "$STICK")" = "$z0" ] && ok release_build_never_writes_a_plain_file || { bad release_build_never_writes_a_plain_file "rc=$rc"; cat "$W/o7"; }

# 7. --list works with the real lsblk (a container has no USB sticks; it must not fail or list the system disk).
"$REL" --list >"$W/o8" 2>&1; rc=$?
[ "$rc" = 0 ] && ok list_runs || { bad list_runs "rc=$rc"; cat "$W/o8"; }

if [ "$FAILS" = 0 ]; then echo "USB WRITE OK"; else echo "USB WRITE RED: $FAILS failed"; exit 1; fi
