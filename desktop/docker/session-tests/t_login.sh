#!/usr/bin/env bash
# pikko-login against the rig's logind and Accounts mocks on a private system bus.
#   desktop/docker/rig-run.sh desktop/docker/session-tests/run.sh t_login
# shellcheck source-path=SCRIPTDIR
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.." || exit 2
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

trap rig_down EXIT
mkdir -p "$RIG_OUT"
RIG_RUNTIME="$(mktemp -d /tmp/rig-runtime.XXXXXX)"
chmod 700 "$RIG_RUNTIME"
rig_mock_start_file "$RIG_DIR/logind_mock.py" org.freedesktop.login1 || exit 1
rig_mock_start_file "$RIG_DIR/accounts_mock.py" org.freedesktop.Accounts || exit 1
export PIKKO_LOGIND_CALLS="$RIG_OUT/mock-logind.calls"
unset XDG_SESSION_ID

cargo test --manifest-path desktop/Cargo.toml -p pikko-login -- --test-threads=4 >&2 || exit 1
cargo clippy --manifest-path desktop/Cargo.toml -p pikko-login --all-targets -- -D warnings >&2 || exit 1
