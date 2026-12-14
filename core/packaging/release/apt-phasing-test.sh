#!/bin/sh
# Proves apt reads the Phased-Update-Percentage we inject: serve a built site
# over HTTP, then `apt-get -s upgrade` keeps the package back at a percentage
# that excludes this machine and installs it at 100.
# Run: os/docker/os-run.sh core/packaging/release/apt-phasing-test.sh   (build role, apt only)
# Uses a throwaway GPG key made here and apt's own directories under a temp dir;
# nothing on the host's apt or dpkg state is read or changed.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
server=
cleanup() { [ -z "$server" ] || kill "$server" 2>/dev/null || true; rm -rf "$work"; }
trap cleanup EXIT
fail() { echo "FAIL: $*"; exit 1; }

mkdir -m 700 "$work/gnupg"
GNUPGHOME="$work/gnupg" gpg --batch --quiet --pinentry-mode loopback --passphrase '' \
    --quick-generate-key 'Pikko test key <test@example.invalid>' ed25519 sign never
key=$(GNUPGHOME="$work/gnupg" gpg --batch --armor --export-secret-keys)

# phasetest 2.0 is offered; 1.0 is "installed" in a status file of our own.
mkdir -p "$work/pool/main/p/phasetest" "$work/d/DEBIAN"
printf 'Package: phasetest\nVersion: 2.0\nArchitecture: all\nMaintainer: Test <test@example.invalid>\nDescription: phasing test\n' > "$work/d/DEBIAN/control"
dpkg-deb -Zgzip --build "$work/d" "$work/pool/main/p/phasetest/phasetest_2.0_all.deb" >/dev/null
cat > "$work/status" <<'S'
Package: phasetest
Status: install ok installed
Priority: optional
Section: misc
Installed-Size: 1
Maintainer: Test <test@example.invalid>
Architecture: all
Version: 1.0
Description: phasing test

S
build_site() { # percent
    printf 'phasetest 2.0 %s\n' "$1" > "$work/table"
    PIKKO_APT_SIGNING_KEY=$key sh "$here/build-apt-site.sh" "$work/site" "$work/pool" "$work/table" >/dev/null
}
build_site 50
sh "$here/verify-apt-site.sh" "$work/site" "$work/site/pikko-archive-keyring.gpg" --require-version 2.0 >/dev/null

port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/site" >/dev/null 2>&1 &
server=$!
for _ in $(seq 1 50); do
    python3 -c "import socket,sys; socket.create_connection(('127.0.0.1', $port), 1)" 2>/dev/null && break
    sleep 0.1
done
echo "deb [signed-by=$work/site/pikko-archive-keyring.gpg] http://127.0.0.1:$port/ stable main" > "$work/sources.list"

apt() { # machine-id args...
    id=$1
    shift
    apt-get -o "Dir::State=$work/state" -o "Dir::State::status=$work/status" -o "Dir::Cache=$work/cache" \
        -o "Dir::Etc::sourcelist=$work/sources.list" -o Dir::Etc::sourceparts=/dev/null \
        -o Dir::Etc::trusted=/dev/null -o Dir::Etc::trustedparts=/dev/null \
        -o APT::Architecture=amd64 -o Debug::NoLocking=1 -o "APT::Machine-ID=$id" "$@"
}
refresh() {
    rm -rf "$work/state/lists" "$work/cache"
    mkdir -p "$work/state/lists/partial" "$work/cache/archives/partial"
    apt 00000000000000000000000000000000 -qq update >"$work/update.log" 2>&1 || { cat "$work/update.log"; fail "apt-get update failed"; }
}
upgrade() { apt "$1" -s upgrade 2>&1; }
installs() { upgrade "$1" | grep -q '^Inst phasetest '; }
kept_back() { upgrade "$1" | grep -A3 -e 'kept back' -e 'deferred due to phasing' | grep -q 'phasetest'; }

refresh
# At 50%, some machine ids are held back and some are not; hold back must be the
# field's doing, so the same ids all install at 100.
held=; passed=
for _ in $(seq 1 40); do
    id=$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')
    if kept_back "$id"; then
        [ -n "$held" ] || held=$id
    elif installs "$id"; then
        [ -n "$passed" ] || passed=$id
    else
        upgrade "$id"; fail "machine $id neither installs nor is kept back"
    fi
    [ -z "$held" ] || [ -z "$passed" ] || break
done
[ -n "$held" ] || { upgrade 11111111111111111111111111111111; fail "no machine id was kept back at 50: apt does not read our Phased-Update-Percentage"; }
[ -n "$passed" ] || fail "no machine id installed at 50"

build_site 100
refresh
installs "$held" || { upgrade "$held"; fail "the held-back machine did not install at 100"; }
installs "$passed" || fail "the other machine did not install at 100"

build_site 0
refresh
kept_back "$held" || { upgrade "$held"; fail "a machine installed at 0"; }
kept_back "$passed" || fail "a machine installed at 0"
echo "APT PHASING TEST OK"
