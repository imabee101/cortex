#!/usr/bin/env bash
# Seed the update feed on the production host: the install scripts and changelogs served under /cli. Run as root.
# The server (cortex-api, edge, engine, Postgres) and the cortex-deploy user come from cortex-engine's
# deploy/host/install.sh, which must have run first. Releases after this come from the CI workflow. Idempotent.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
DIST=/opt/cortex/dist
[[ $EUID -eq 0 ]] || { echo "run as root" >&2; exit 1; }
id cortex-deploy >/dev/null 2>&1 || { echo "cortex-deploy is missing: run cortex-engine's deploy/host/install.sh first" >&2; exit 1; }

install -d -m 0755 -o cortex-deploy -g cortex-deploy "$DIST" "$DIST/changelogs"
SCRIPTS=$(cd "$HERE/../crates/codegen/cortex-pager/scripts" && pwd)
install -m 0644 -o cortex-deploy -g cortex-deploy "$SCRIPTS"/install.sh "$SCRIPTS"/install.ps1 "$SCRIPTS"/install-enterprise.sh "$SCRIPTS"/install-enterprise.ps1 "$DIST/"
install -m 0644 -o cortex-deploy -g cortex-deploy "$HERE"/changelogs/* "$DIST/changelogs/"
install -m 0644 "$HERE/cortex-runner.service" /etc/systemd/system/
systemctl daemon-reload
