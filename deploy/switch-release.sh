#!/usr/bin/env bash
# Root-owned release switcher invoked via sudo by cortex-deploy.
# Validates the release timestamp strictly so sudoers never needs a path wildcard.
set -euo pipefail

stamp=${1:?release timestamp required (YYYYMMDDTHHMMSSZ)}
if [[ ! "$stamp" =~ ^[0-9]{8}T[0-9]{6}Z$ ]]; then
  echo "switch-release: invalid release timestamp: $stamp" >&2
  exit 1
fi

rel="/opt/cortex/releases/$stamp"
if [[ ! -d "$rel" || ! -x "$rel/cortex-api" ]]; then
  echo "switch-release: missing executable $rel/cortex-api" >&2
  exit 1
fi

/usr/bin/ln -sfn "$rel" /opt/cortex/current
/usr/bin/systemctl restart cortex-api.service
