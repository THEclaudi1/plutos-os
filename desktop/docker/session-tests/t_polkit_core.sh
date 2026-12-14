#!/usr/bin/env bash
# pikko-polkit's agent core against the rig's polkit Authority mock on a private system bus.
#   desktop/docker/rig-run.sh desktop/docker/session-tests/run.sh t_polkit_core
# shellcheck source-path=SCRIPTDIR
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.." || exit 2
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

trap rig_down EXIT
mkdir -p "$RIG_OUT"
RIG_RUNTIME="$(mktemp -d /tmp/rig-runtime.XXXXXX)"
chmod 700 "$RIG_RUNTIME"
rig_mock_start_file "$RIG_DIR/polkit_authority_mock.py" org.freedesktop.PolicyKit1 || exit 1
export PIKKO_POLKIT_CALLS="$RIG_OUT/mock-polkit_authority.calls"
export PIKKO_POLKIT_BEGIN="$RIG_DIR/polkit_begin.py"

cargo test --manifest-path desktop/Cargo.toml -p pikko-polkit -- --test-threads=4 >&2 || exit 1
cargo clippy --manifest-path desktop/Cargo.toml -p pikko-polkit --all-targets -- -D warnings >&2 || exit 1
