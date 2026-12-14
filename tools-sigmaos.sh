#!/usr/bin/env bash
# SigmaOS interconnect hook for SigmaOS-netplan.
set -euo pipefail
cmd="${1:-status}"
case "$cmd" in
  status) echo "netplan: $(command -v netplan 2>/dev/null || echo 'sigmaos build pending')" ;;
  info) echo "SigmaOS-netplan — declarative network configuration" ;;
  *) echo "usage: tools-sigmaos.sh {status|info}" >&2; exit 2 ;;
esac
