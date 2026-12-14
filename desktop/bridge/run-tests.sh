#!/usr/bin/env bash
# Tests, lints and the generated-TypeScript check for pikko-bridge.
# `cargo test` regenerates desktop/ui/src/gen; the committed copy must match.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

gen=desktop/ui/src/gen

# ts-rs resolves `export_to` against TS_RS_EXPORT_DIR; set, it would write
# the generated files somewhere other than $gen.
if [ -n "${TS_RS_EXPORT_DIR+x}" ]; then
    echo "FAIL: TS_RS_EXPORT_DIR is set; unset it so the TypeScript types go to $gen" >&2
    exit 1
fi

# First, before anything regenerates them: are the files on disk current?
cargo test --manifest-path desktop/Cargo.toml -p pikko-bridge --test decode bindings_are_current

cargo test --manifest-path desktop/Cargo.toml -p pikko-bridge
cargo clippy --manifest-path desktop/Cargo.toml -p pikko-bridge --all-targets -- -D warnings

# Then: are they committed? (Skipped where git is missing, as in the rig;
# the first check above already compared the files on disk.)
if command -v git >/dev/null 2>&1; then
    if ! git diff --exit-code -- "$gen"; then
        echo "FAIL: $gen differs from the Rust types; commit the regenerated files" >&2
        exit 1
    fi
    untracked="$(git ls-files --others --exclude-standard -- "$gen")"
    if [ -n "$untracked" ]; then
        echo "FAIL: generated files not committed:" >&2
        echo "$untracked" >&2
        exit 1
    fi
else
    echo "note: git not installed; skipped the committed-copy check" >&2
fi
echo "BRIDGE TESTS PASSED"
