#!/usr/bin/env bash
# Deletes the client VMs. The server VM, firewall rules and network are kept
# unless DELETE_SERVER=1 (the server may be a VM you made yourself).
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh
gc compute instances delete "${CLIENT_VMS[@]}" --zone "$ZONE" --quiet
if [[ "${DELETE_SERVER:-0}" == 1 ]]; then
    gc compute instances delete "$SERVER_VM" --zone "$ZONE" --quiet
fi
