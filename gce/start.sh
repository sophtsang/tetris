#!/usr/bin/env bash
# Starts the testbed VMs again (tune.sh reruns on boot).
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh
gc compute instances start "$SERVER_VM" "${CLIENT_VMS[@]}" --zone "$ZONE"
