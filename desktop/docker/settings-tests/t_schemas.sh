#!/usr/bin/env bash
# Settings schemas test: the new org.pikkoos.* schemas compile strictly, and
# every PrefKey names a schema and key that exists. Keys another sub-project
# owns (KEYS_OWNED_ELSEWHERE) are skipped with a note while their schema is
# missing, and checked once it exists. Run inside the rig:
#   desktop/docker/rig-run.sh desktop/docker/settings-tests/t_schemas.sh
set -euo pipefail
cd "$(dirname "$0")/../../.."

SCHEMAS="$PWD/desktop/session/data/schemas"
glib-compile-schemas --strict --dry-run "$SCHEMAS"

OUT="$(mktemp -d /tmp/pikko-schemas.XXXXXX)"
trap 'rm -rf "$OUT"' EXIT
glib-compile-schemas --strict --targetdir="$OUT" "$SCHEMAS"
export GSETTINGS_SCHEMA_DIR="$OUT${GSETTINGS_SCHEMA_DIR:+:$GSETTINGS_SCHEMA_DIR}"
# The system schemas (gsettings-desktop-schemas) are on the default path too;
# GSETTINGS_SCHEMA_DIR only adds ours.

# The keys another sub-project creates, as "schema key" lines.
OWNED="$(cargo run -q --manifest-path desktop/Cargo.toml -p pikko-syscore --example prefkeys -- --owned-elsewhere)"
ALL="$(cargo run -q --manifest-path desktop/Cargo.toml -p pikko-syscore --example prefkeys)"
SCHEMA_LIST="$(gsettings list-schemas)"

fail=0
checked=0
while read -r schema key; do
  [ -n "$schema" ] || continue
  owned=0
  if grep -qxF -- "$schema $key" <<<"$OWNED"; then owned=1; fi
  if ! grep -qxF -- "$schema" <<<"$SCHEMA_LIST"; then
    if [ "$owned" = 1 ]; then
      echo "note: skipping $schema $key (the owner's schema isn't here yet)"
      continue
    fi
    echo "MISSING SCHEMA: $schema ($key)" >&2
    fail=1
    continue
  fi
  if ! gsettings list-keys "$schema" | grep -qxF -- "$key"; then
    if [ "$owned" = 1 ]; then
      echo "note: skipping $schema $key (the owner hasn't added the key yet)"
      continue
    fi
    echo "MISSING KEY: $schema $key" >&2
    fail=1
    continue
  fi
  checked=$((checked + 1))
done <<<"$ALL"

[ "$fail" = 0 ] || exit 1
echo "checked $checked keys"
echo "SCHEMAS OK"
