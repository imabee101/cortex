#!/usr/bin/env bash
# Zero-hardcoding Caddy launcher for cortex-edge.
# Resolves the host's LAN IPv4 for EDGE_DOMAIN from DNS (nuc-k3s unbound) and verifies
# it belongs to a local interface, while Caddyfile binds tcp6/[::] for any host IPv6.
#
# Usage:
#   cortex-edge.sh run
#   cortex-edge.sh reload
set -euo pipefail

ENV_FILE="${CORTEX_EDGE_ENV:-/etc/cortex/edge.env}"
if [[ -r "$ENV_FILE" ]]; then
  while IFS='=' read -r key value || [[ -n "$key" ]]; do
    [[ "$key" =~ ^[A-Z_][A-Z0-9_]*$ ]] || continue
    [[ -n "${!key+x}" ]] || export "$key=$value"
  done <"$ENV_FILE"
fi

EDGE_DOMAIN="${EDGE_DOMAIN:-llm.imabee.com}"
CADDYFILE="${CADDYFILE:-/etc/cortex/Caddyfile}"
ADMIN_SOCK="${ADMIN_SOCK:-unix//run/cortex-edge/admin.sock}"

resolve_local_ipv4() {
  local local_ips ip
  local_ips="$(ip -4 -o addr show 2>/dev/null | awk '{print $4}' | cut -d/ -f1)"
  for ip in $(getent ahostsv4 "$EDGE_DOMAIN" 2>/dev/null | awk '$2 == "STREAM" {print $1}' | sort -u); do
    if grep -qxF "$ip" <<<"$local_ips"; then
      echo "$ip"
      return 0
    fi
  done
  return 1
}

if [[ -z "${CORTEX_EDGE_IPV4:-}" ]]; then
  for _ in 1 2 3 4 5; do
    if CORTEX_EDGE_IPV4="$(resolve_local_ipv4)"; then
      break
    fi
    sleep 2
  done
fi

if [[ -z "${CORTEX_EDGE_IPV4:-}" ]]; then
  echo "cortex-edge: could not resolve a local IPv4 address for $EDGE_DOMAIN" >&2
  exit 1
fi
export CORTEX_EDGE_IPV4

case "${1:-}" in
  run)
    exec /usr/bin/caddy run --config "$CADDYFILE" --adapter caddyfile
    ;;
  reload)
    exec /usr/bin/caddy reload --config "$CADDYFILE" --adapter caddyfile --address "$ADMIN_SOCK" --force
    ;;
  *)
    echo "usage: $0 {run|reload}" >&2
    exit 2
    ;;
esac
