#!/usr/bin/env bash
# Regenerates core/packaging/THIRD-PARTY-NOTICES.txt (see
# tools/third-party-notices.py). Run after a Cargo.lock or package-lock.json
# changes; CI fails when the committed file is out of date.
#   tools/third-party-notices.sh
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target/notices
chmod a+rwx target/notices
desktop/docker/rig-run.sh python3 tools/third-party-notices.py cargo \
  core/Cargo.toml desktop/Cargo.toml os/Cargo.toml --out target/notices/crates.json
desktop/docker/ui-run.sh python3 /src/tools/third-party-notices.py npm /src/desktop/ui \
  --out /src/target/notices/npm.json
python3 tools/third-party-notices.py write target/notices/crates.json target/notices/npm.json \
  --out core/packaging/THIRD-PARTY-NOTICES.txt
echo "core/packaging/THIRD-PARTY-NOTICES.txt: $(grep -c "^-\{78\}$" core/packaging/THIRD-PARTY-NOTICES.txt) licence texts"
